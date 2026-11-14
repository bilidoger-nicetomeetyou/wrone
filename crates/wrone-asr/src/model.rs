use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use wrone_foundation::{Result, WroneError};

/// File layout for a streaming sherpa-onnx zipformer transducer profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StreamingModelPaths {
    pub encoder: PathBuf,
    pub decoder: PathBuf,
    pub joiner: PathBuf,
    pub tokens: PathBuf,
    pub sample_rate: u32,
}

impl StreamingModelPaths {
    /// Discover a streaming zipformer profile inside `dir`.
    ///
    /// sherpa-onnx release archives embed the training epoch in file names
    /// (`encoder-epoch-34-avg-19.int8.onnx`), so the exact names are not
    /// predictable. The int8 variants are preferred when present.
    pub fn from_dir(dir: &Path) -> Result<Self> {
        Ok(Self {
            encoder: pick_model(dir, "encoder", true)?,
            decoder: pick_model(dir, "decoder", false)?,
            joiner: pick_model(dir, "joiner", true)?,
            tokens: require_file(&dir.join("tokens.txt"))?,
            sample_rate: 16_000,
        })
    }

    pub fn require_files(&self) -> Result<()> {
        for path in [&self.encoder, &self.decoder, &self.joiner] {
            require_file(path)?;
            validate_onnx_model(path)?;
        }
        require_file(&self.tokens)?;
        validate_tokens(&self.tokens)?;
        if self.sample_rate != 16_000 {
            return Err(WroneError::Asr(format!(
                "streaming zipformer expects 16 kHz, got {}",
                self.sample_rate
            )));
        }
        Ok(())
    }
}

/// Offline (second-pass) model layout. SenseVoice ships a single ONNX file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineModelPaths {
    pub model: PathBuf,
    pub tokens: PathBuf,
    /// `auto`, `zh`, `en`, `ja`, `ko`, `yue`, or empty for the model default.
    pub language: Option<String>,
    pub use_itn: bool,
    pub sample_rate: u32,
}

impl OfflineModelPaths {
    pub fn from_dir(dir: &Path) -> Result<Self> {
        Ok(Self {
            model: pick_model(dir, "model", true)?,
            tokens: require_file(&dir.join("tokens.txt"))?,
            language: None,
            use_itn: true,
            sample_rate: 16_000,
        })
    }

    pub fn require_files(&self) -> Result<()> {
        require_file(&self.model)?;
        validate_onnx_model(&self.model)?;
        require_file(&self.tokens)?;
        validate_tokens(&self.tokens)?;
        if self.sample_rate != 16_000 {
            return Err(WroneError::Asr(format!(
                "sensevoice expects 16 kHz, got {}",
                self.sample_rate
            )));
        }
        Ok(())
    }
}

fn require_file(path: &Path) -> Result<PathBuf> {
    if path.is_file() {
        Ok(path.to_path_buf())
    } else {
        Err(WroneError::ModelMissing(path.display().to_string()))
    }
}

/// Pick the best `<prefix>*<.int8>.onnx` file in `dir`.
fn pick_model(dir: &Path, prefix: &str, prefer_int8: bool) -> Result<PathBuf> {
    let entries = fs::read_dir(dir)
        .map_err(|err| WroneError::ModelMissing(format!("cannot list {}: {err}", dir.display())))?;
    let mut candidates: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(prefix) && name.ends_with(".onnx"))
        })
        .collect();
    if candidates.is_empty() {
        return Err(WroneError::ModelMissing(format!(
            "no {prefix}*.onnx in {}",
            dir.display()
        )));
    }
    candidates.sort();
    let int8: Vec<PathBuf> = candidates
        .iter()
        .filter(|path| path.to_string_lossy().contains(".int8."))
        .cloned()
        .collect();
    let chosen = match (prefer_int8, int8.is_empty()) {
        (true, false) => int8.first().cloned(),
        (false, false) => candidates
            .iter()
            .find(|path| !path.to_string_lossy().contains(".int8."))
            .cloned()
            .or_else(|| candidates.first().cloned()),
        _ => candidates.first().cloned(),
    };
    Ok(chosen.expect("candidates is not empty"))
}

fn corrupt(path: &Path, reason: impl std::fmt::Display) -> WroneError {
    WroneError::Asr(format!(
        "model file {} is corrupt: {reason}",
        path.display()
    ))
}

fn skip_exact<R: Read>(reader: &mut R, len: u64) -> std::io::Result<()> {
    let copied = std::io::copy(&mut (&mut *reader).take(len), &mut std::io::sink())?;
    if copied == len {
        Ok(())
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            format!("expected {len} more bytes, got {copied}"),
        ))
    }
}

fn read_varint_bounded<R: Read>(reader: &mut R, remaining: &mut u64) -> std::io::Result<u64> {
    let mut value = 0_u64;
    for shift in (0..70).step_by(7) {
        if *remaining == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "truncated protobuf varint",
            ));
        }
        let mut byte = [0_u8; 1];
        reader.read_exact(&mut byte)?;
        *remaining -= 1;
        value |= u64::from(byte[0] & 0x7f) << shift;
        if byte[0] & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "protobuf varint is longer than 10 bytes",
    ))
}

fn read_varint_slice(buf: &[u8]) -> Option<(u64, usize)> {
    let mut value = 0_u64;
    for (index, byte) in buf.iter().copied().take(10).enumerate() {
        value |= u64::from(byte & 0x7f) << (index * 7);
        if byte & 0x80 == 0 {
            return Some((value, index + 1));
        }
    }
    None
}

/// Validate the protobuf envelope of an ONNX model before handing it to
/// sherpa-onnx. The C API throws a C++ exception for malformed models, which
/// aborts the process instead of returning `NULL`; structural validation turns
/// that crash into an explicit ASR error (W-028 fault injection).
fn validate_onnx_model(path: &Path) -> Result<()> {
    let file = File::open(path).map_err(|err| corrupt(path, err))?;
    let total = file.metadata().map_err(|err| corrupt(path, err))?.len();
    // The smallest real transducer graph is far larger; this also rejects
    // empty files left behind by a failed copy.
    if total < 16 {
        return Err(corrupt(
            path,
            format!("file is only {total} bytes, too small to be an ONNX model"),
        ));
    }

    let mut reader = BufReader::new(file);
    let mut remaining = total;
    let mut has_ir_version = false;
    let mut has_graph = false;
    let mut has_opset = false;

    while remaining > 0 {
        let tag =
            read_varint_bounded(&mut reader, &mut remaining).map_err(|err| corrupt(path, err))?;
        let field = tag >> 3;
        let wire = (tag & 0x07) as u8;
        if field == 0 {
            return Err(corrupt(path, "protobuf field number 0 is invalid"));
        }
        match wire {
            0 => {
                let value = read_varint_bounded(&mut reader, &mut remaining)
                    .map_err(|err| corrupt(path, err))?;
                if field == 1 {
                    if value == 0 {
                        return Err(corrupt(path, "ir_version is zero"));
                    }
                    has_ir_version = true;
                }
            }
            1 => skip_exact(&mut reader, 8).map_err(|err| corrupt(path, err))?,
            2 => {
                let len = read_varint_bounded(&mut reader, &mut remaining)
                    .map_err(|err| corrupt(path, err))?;
                if len > remaining {
                    return Err(corrupt(
                        path,
                        format!("field {field} declares {len} bytes but only {remaining} remain"),
                    ));
                }
                match field {
                    7 => {
                        let graph_ok =
                            validate_graph(&mut reader, len).map_err(|err| corrupt(path, err))?;
                        if !graph_ok {
                            return Err(corrupt(path, "graph has no nodes or initializers"));
                        }
                        has_graph = true;
                        remaining -= len;
                    }
                    8 => {
                        skip_exact(&mut reader, len).map_err(|err| corrupt(path, err))?;
                        has_opset = true;
                        remaining -= len;
                    }
                    _ => {
                        skip_exact(&mut reader, len).map_err(|err| corrupt(path, err))?;
                        remaining -= len;
                    }
                }
            }
            5 => skip_exact(&mut reader, 4).map_err(|err| corrupt(path, err))?,
            other => {
                return Err(corrupt(
                    path,
                    format!("unsupported protobuf wire type {other}"),
                ));
            }
        }
    }

    if !has_ir_version {
        return Err(corrupt(path, "missing ir_version"));
    }
    if !has_graph {
        return Err(corrupt(path, "missing graph"));
    }
    if !has_opset {
        return Err(corrupt(path, "missing opset_import"));
    }
    Ok(())
}

/// Parse the start of a `GraphProto` without loading a multi-hundred-megabyte
/// tensor blob into memory. `true` means the graph has at least one node or
/// initializer, which every executable ONNX graph must have.
fn validate_graph<R: Read>(reader: &mut R, len: u64) -> std::io::Result<bool> {
    const PREFIX: u64 = 64 * 1024;
    if len < 4 {
        return Ok(false);
    }
    let prefix_len = len.min(PREFIX) as usize;
    let mut prefix = vec![0_u8; prefix_len];
    reader.read_exact(&mut prefix)?;

    let mut pos = 0_usize;
    let mut has_node = false;
    let mut has_initializer = false;
    let mut malformed = None;
    while pos < prefix.len() {
        let Some((tag, used)) = read_varint_slice(&prefix[pos..]) else {
            malformed = Some("truncated graph field tag");
            break;
        };
        let field = tag >> 3;
        let wire = (tag & 0x07) as u8;
        pos += used;
        match wire {
            0 => {
                let Some((_, used)) = read_varint_slice(&prefix[pos..]) else {
                    // The prefix boundary may cut the last field; that is
                    // fine as long as an earlier node was already seen.
                    break;
                };
                pos += used;
            }
            1 => {
                if prefix.len() - pos < 8 {
                    break;
                }
                pos += 8;
            }
            5 => {
                if prefix.len() - pos < 4 {
                    break;
                }
                pos += 4;
            }
            2 => {
                let Some((field_len, used)) = read_varint_slice(&prefix[pos..]) else {
                    break;
                };
                let field_len = field_len as usize;
                if field_len > prefix.len() - pos - used {
                    // Prefix cut this field in half.
                    break;
                }
                if field == 1 {
                    has_node = true;
                } else if field == 5 {
                    has_initializer = true;
                }
                pos += used + field_len;
            }
            other => {
                malformed = Some(if other == 3 || other == 4 {
                    "protobuf groups are not valid in ONNX"
                } else {
                    "invalid protobuf wire type in graph"
                });
                break;
            }
        }
        if field == 0 {
            malformed = Some("graph field number 0 is invalid");
            break;
        }
    }

    // Consume the remainder so the caller's length accounting stays exact.
    skip_exact(reader, len - prefix_len as u64)?;
    if let Some(reason) = malformed {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, reason));
    }
    Ok(has_node || has_initializer)
}

fn validate_tokens(path: &Path) -> Result<()> {
    let file = File::open(path).map_err(|err| corrupt(path, err))?;
    let mut ids = HashSet::new();
    let mut count = 0_usize;
    for (index, line) in BufReader::new(file).lines().enumerate() {
        let line = line.map_err(|err| corrupt(path, err))?;
        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }
        let Some((token, id)) = line.rsplit_once(char::is_whitespace) else {
            return Err(corrupt(path, format!("line {} has no token id", index + 1)));
        };
        if token.trim().is_empty() {
            return Err(corrupt(
                path,
                format!("line {} has an empty token", index + 1),
            ));
        }
        let id: u32 = id.trim().parse().map_err(|_| {
            corrupt(
                path,
                format!("line {} has a non-numeric token id {id:?}", index + 1),
            )
        })?;
        if !ids.insert(id) {
            return Err(corrupt(
                path,
                format!("line {} repeats token id {id}", index + 1),
            ));
        }
        count += 1;
        if count > 2_000_000 {
            return Err(corrupt(path, "tokens file is implausibly large"));
        }
    }
    if count < 2 {
        return Err(corrupt(
            path,
            format!("tokens file has {count} entries, expected at least 2"),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKENS: &str = "<blk> 0\n▁ni 1\n你 2\n";

    /// Minimal structurally valid ONNX envelope: ir_version, one graph node,
    /// one initializer, and opset_import.
    fn minimal_onnx() -> Vec<u8> {
        let node = [0x0a, 0x01, b'x'];
        let initializer = [0x08, 0x01];
        let mut graph = vec![0x0a, node.len() as u8];
        graph.extend(node);
        graph.extend([0x2a, initializer.len() as u8]);
        graph.extend(initializer);
        let mut model = vec![0x08, 0x07];
        model.extend([0x3a, graph.len() as u8]);
        model.extend(graph);
        model.extend([0x42, 0x02, 0x08, 0x01]);
        model
    }

    fn write_fixture(dir: &Path, name: &str) {
        std::fs::write(dir.join(name), minimal_onnx()).unwrap();
    }

    fn write_tokens(dir: &Path) {
        std::fs::write(dir.join("tokens.txt"), TOKENS).unwrap();
    }

    #[test]
    fn discovers_epoch_suffixed_zipformer_files() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        for name in [
            "encoder-epoch-34-avg-19.onnx",
            "encoder-epoch-34-avg-19.int8.onnx",
            "decoder-epoch-34-avg-19.onnx",
            "joiner-epoch-34-avg-19.onnx",
            "joiner-epoch-34-avg-19.int8.onnx",
        ] {
            write_fixture(dir, name);
        }
        write_tokens(dir);

        let paths = StreamingModelPaths::from_dir(dir).unwrap();
        assert!(paths.encoder.to_string_lossy().contains("int8"));
        assert!(paths.joiner.to_string_lossy().contains("int8"));
        assert!(!paths.decoder.to_string_lossy().contains("int8"));
        paths.require_files().unwrap();
    }

    #[test]
    fn garbage_onnx_is_rejected_before_sherpa() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("encoder.onnx");
        std::fs::write(&path, b"not-an-onnx-model").unwrap();
        let err = validate_onnx_model(&path).unwrap_err();
        assert!(matches!(err, WroneError::Asr(_)), "{err}");
        assert!(err.to_string().contains("corrupt"), "{err}");
    }

    #[test]
    fn truncated_onnx_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("encoder.onnx");
        let mut bytes = minimal_onnx();
        bytes.truncate(bytes.len() - 2);
        std::fs::write(&path, bytes).unwrap();
        let err = validate_onnx_model(&path).unwrap_err();
        assert!(matches!(err, WroneError::Asr(_)), "{err}");
    }

    #[test]
    fn graph_without_nodes_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("encoder.onnx");
        // ir_version + graph with only a name + opset_import.
        let bytes = [
            0x08, 0x07, 0x3a, 0x0a, 0x12, 0x08, b'n', b'o', b'd', b'e', b'l', b'e', b's', b's',
            0x42, 0x02, 0x08, 0x01,
        ];
        std::fs::write(&path, bytes).unwrap();
        let err = validate_onnx_model(&path).unwrap_err();
        assert!(err.to_string().contains("graph"), "{err}");
    }

    #[test]
    fn garbage_tokens_are_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("tokens.txt");
        std::fs::write(&path, "garbage\n").unwrap();
        let err = validate_tokens(&path).unwrap_err();
        assert!(err.to_string().contains("corrupt"), "{err}");
    }

    #[test]
    fn duplicate_token_ids_are_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("tokens.txt");
        std::fs::write(&path, "<blk> 0\n▁ni 0\n").unwrap();
        let err = validate_tokens(&path).unwrap_err();
        assert!(err.to_string().contains("repeats token id"), "{err}");
    }

    #[test]
    fn valid_fixture_passes_validation() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("encoder.onnx");
        std::fs::write(&path, minimal_onnx()).unwrap();
        validate_onnx_model(&path).unwrap();
        let tokens = tmp.path().join("tokens.txt");
        std::fs::write(&tokens, TOKENS).unwrap();
        validate_tokens(&tokens).unwrap();
    }

    #[test]
    fn missing_directory_is_reported() {
        let err = StreamingModelPaths::from_dir(Path::new("/definitely/missing")).unwrap_err();
        assert!(matches!(err, WroneError::ModelMissing(_)));
    }

    #[test]
    fn missing_offline_model_is_reported() {
        let tmp = tempfile::tempdir().unwrap();
        let err = OfflineModelPaths::from_dir(tmp.path()).unwrap_err();
        assert!(matches!(err, WroneError::ModelMissing(_)));
    }
}
