//! Desktop notifications shared by the daemon and the tray integration.
//!
//! Notifications are best effort and never a control path. They deliberately
//! use `notify-send` instead of the XDG portal so a missing or misconfigured
//! portal cannot block dictation (ADR-013).

pub trait Notifier: Send + Sync {
    fn notify(&self, summary: &str, body: &str);
}

pub struct CommandNotifier;

impl Notifier for CommandNotifier {
    fn notify(&self, summary: &str, body: &str) {
        match std::process::Command::new("notify-send")
            .arg("--app-name=wrone")
            .arg("--urgency=normal")
            .arg(summary)
            .arg(body)
            .status()
        {
            Ok(status) if status.success() => {}
            Ok(status) => tracing::warn!(%status, "notify-send exited unsuccessfully"),
            Err(err) => tracing::warn!(error = %err, "cannot run notify-send"),
        }
    }
}

pub struct NullNotifier;

impl Notifier for NullNotifier {
    fn notify(&self, _summary: &str, _body: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_notifier_is_a_no_op() {
        let notifier = NullNotifier;
        notifier.notify("Wrone", "test");
    }
}
