//! The shell's [\`AlertSink\`]: each alert the engine claimed goes to the operating system once,
//! or nowhere while the switch is off.

use work_time_core::model::Alert;
use work_time_core::notify::alert_message;
use wt_shell::AlertSink;

use super::live::Notifications;

/// Returns \`sent\`, \`failed\` or \`off\` for every alert, which the timer records against its
/// key. The engine claims each key once, so nothing here ever posts an alert twice, and an alert
/// recorded \`off\` or \`failed\` is never sent later, also after the switch goes back on.
pub struct NotifySink {
    live: Notifications,
}

impl NotifySink {
    pub(super) fn new(live: Notifications) -> Self {
        NotifySink { live }
    }
}

impl AlertSink for NotifySink {
    fn deliver(&mut self, alerts: &[Alert]) -> Vec<(String, &'static str)> {
        let enabled = self.live.enabled();
        let results: Vec<(String, &'static str)> = alerts
            .iter()
            .map(|alert| {
                let result = if !enabled {
                    "off"
                } else if self.live.os().post(alert.key(), &alert_message(alert)) {
                    "sent"
                } else {
                    "failed"
                };
                (alert.key().to_string(), result)
            })
            .collect();
        if results.iter().any(|(_, r)| *r == "failed") {
            self.live.refresh();
        }
        results
    }
}
