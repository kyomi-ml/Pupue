//! Ordering belongs to the controller thread. A connection changes at both
//! edges, so a response from the previous device can never enable its successor.
use super::{Command, Value};

#[derive(Default)]
pub(crate) struct SessionOrder {
    epoch: u64,
    revision: u64,
    paused_at: u64,
}

impl SessionOrder {
    pub fn connection_changed(&mut self) {
        self.epoch += 1;
    }

    pub fn stamp(&mut self, snapshot: &mut Value) {
        self.revision += 1;
        snapshot["connection"] = self.epoch.into();
        snapshot["revision"] = self.revision.into();
    }

    pub fn accept(&mut self, command: &Command) -> Result<(), String> {
        match command {
            Command::Pause(true, id, _) => self.paused_at = self.paused_at.max(*id),
            Command::Pause(false, id, _)
            | Command::ResumeSession(id, _)
            | Command::PixelStart(id, _, _)
                if *id <= self.paused_at =>
            {
                return Err("Более новая команда паузы уже выполнена.".into());
            }
            Command::Pause(false, _, epoch)
            | Command::ResumeSession(_, epoch)
            | Command::PixelStart(_, epoch, _)
            | Command::Trigger(_, epoch)
            | Command::Flash(epoch)
            | Command::Apply(_, epoch)
                if *epoch != self.epoch =>
            {
                return Err(
                    "Подключение изменилось. Проверьте состояние и повторите действие.".into(),
                );
            }
            _ => {}
        }
        Ok(())
    }

    pub fn new_window(&mut self) {
        // UI sequence numbers are local to the lifetime of one desktop window.
        self.paused_at = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn old_device_commands_cannot_resume_or_change_another_device() {
        let mut order = SessionOrder::default();
        let mut before = json!({});
        order.stamp(&mut before);
        order.connection_changed();
        order.connection_changed();
        let mut after = json!({});
        order.stamp(&mut after);
        assert!(after["revision"].as_u64() > before["revision"].as_u64());
        assert_eq!(after["connection"], 2);
        for command in [
            Command::Pause(false, 8, 0),
            Command::ResumeSession(8, 0),
            Command::PixelStart(8, 0, "ru".into()),
            Command::Trigger(true, 0),
            Command::Flash(0),
        ] {
            assert!(order.accept(&command).is_err());
        }
        assert!(order.accept(&Command::Pause(true, 9, 0)).is_ok());
        assert!(order.accept(&Command::Pause(false, 8, 2)).is_err());
        assert!(order.accept(&Command::ResumeSession(8, 2)).is_err());
        assert!(order
            .accept(&Command::PixelStart(8, 2, "en".into()))
            .is_err());
        assert!(order.accept(&Command::Pause(false, 10, 2)).is_ok());
        order.new_window();
        assert!(order.accept(&Command::Pause(false, 1, 2)).is_ok());
    }
}
