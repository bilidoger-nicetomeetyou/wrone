# W-009 ASR CER / RTF report

- Status: **PASS**
- Clips: 20 (10 zh, 5 en, 5 mixed) from 5 speakers
- Corpus: ASCEND: A Spontaneous Chinese-English Dataset for Code-switching in Multi-turn Conversation (Lovenia et al., LREC 2022)
- License: CC-BY-SA-4.0
- Engine: wrone 1.0.0 (`b527b3c18215`)

## Aggregate

| Set | Clips | Ref tokens | Streaming CER | Second-pass CER | RTF mean | RTF max | Second pass mean | Peak RSS |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| all | 20 | 344 | 35.76% (123/344) | 7.85% (27/344) | 0.042 | 0.045 | 151 ms | 635 MiB |
| zh | 10 | 203 | 32.02% (65/203) | 4.93% (10/203) | 0.042 | 0.045 | 148 ms | 632 MiB |
| en | 5 | 49 | 57.14% (28/49) | 22.45% (11/49) | 0.042 | 0.043 | 146 ms | 631 MiB |
| mixed | 5 | 92 | 32.61% (30/92) | 6.52% (6/92) | 0.042 | 0.043 | 163 ms | 635 MiB |

CER is unit-cost Levenshtein on Chinese characters and English words: NFKC, lower case, punctuation removed, one-letter runs merged as spelled acronyms, Han characters kept separate. RTF is streaming decode time / audio duration from `wrone transcribe`; RSS is the maximum reported `peak_rss_kb`.

## Per clip

| id | lang | duration | streaming CER | second-pass CER | second pass |
|---|---|---:|---:|---:|---:|
| ascend-te-00007 | zh | 4.69s | 38.10% | 9.52% | 155 ms |
| ascend-te-00152 | zh | 4.61s | 33.33% | 3.70% | 170 ms |
| ascend-te-00210 | zh | 2.74s | 57.14% | 0.00% | 96 ms |
| ascend-te-00223 | zh | 4.03s | 26.67% | 20.00% | 133 ms |
| ascend-va-00361 | zh | 4.84s | 30.43% | 4.35% | 163 ms |
| ascend-va-00362 | zh | 3.65s | 15.00% | 0.00% | 122 ms |
| ascend-va-00113 | zh | 5.66s | 70.37% | 3.70% | 184 ms |
| ascend-va-00116 | zh | 3.51s | 33.33% | 0.00% | 120 ms |
| ascend-va-00042 | zh | 5.12s | 12.90% | 6.45% | 168 ms |
| ascend-va-00253 | zh | 5.31s | 7.14% | 0.00% | 170 ms |
| ascend-te-00318 | en | 3.06s | 50.00% | 0.00% | 107 ms |
| ascend-va-00357 | en | 4.54s | 30.00% | 30.00% | 146 ms |
| ascend-va-00097 | en | 5.47s | 130.77% | 38.46% | 176 ms |
| ascend-te-00039 | en | 5.35s | 27.27% | 18.18% | 170 ms |
| ascend-va-00017 | en | 4.02s | 27.27% | 9.09% | 133 ms |
| ascend-te-00215 | mixed | 3.86s | 28.57% | 7.14% | 128 ms |
| ascend-va-00378 | mixed | 5.95s | 45.83% | 4.17% | 190 ms |
| ascend-va-00134 | mixed | 5.20s | 21.74% | 8.70% | 171 ms |
| ascend-te-00009 | mixed | 4.03s | 63.64% | 18.18% | 131 ms |
| ascend-va-00004 | mixed | 6.02s | 15.00% | 0.00% | 194 ms |

## Disclosure

ASCEND is spontaneous Hong Kong bilingual conversation, not a representative sample of all Mandarin/English speakers. The 20 utterances come from 5 speakers (4 clips each) in the test and validation splits: 10 Chinese-only, 5 English-only and 5 labelled mixed, so these numbers describe this corpus, not a global accuracy claim. The English subset is only 49 reference tokens: a single word error moves its CER by about 2 percentage points, so 5 clips are a smoke bound, not a stable English estimate. The corpus is CC-BY-SA-4.0; the audio under `corpus/` is attributed in `corpus/LICENSE-ASCEND.md` and is not covered by the Wrone code license.
