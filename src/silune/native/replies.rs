use serde_json::Value;
use std::sync::{mpsc, Arc, Mutex, Weak};

// Keep messages ordered across explicit commands. An unconsumed periodic
// snapshot can be replaced only until the next command reply is queued.
enum Item {
    Reply(Value),
    Snapshot(Arc<Mutex<Option<Value>>>),
}

type Pending = Weak<Mutex<Option<Value>>>;

#[derive(Clone)]
pub(super) struct Sender {
    tx: mpsc::SyncSender<Item>,
    tail: Arc<Mutex<Pending>>,
}

pub(super) struct Receiver(mpsc::Receiver<Item>);

pub(super) fn channel() -> (Sender, Receiver) {
    let (tx, rx) = mpsc::sync_channel(96);
    (
        Sender {
            tx,
            tail: Arc::default(),
        },
        Receiver(rx),
    )
}

impl Sender {
    // All callers are workers. Dropping the receiver unblocks a pending
    // send before the window joins any worker.
    pub(super) fn push(&self, message: Value) -> bool {
        let mut tail = self.tail.lock().unwrap_or_else(|e| e.into_inner());
        let item = if message["seq"] == 0 && message["data"]["recording"].is_object() {
            if let Some(slot) = tail.upgrade() {
                let mut value = slot.lock().unwrap_or_else(|e| e.into_inner());
                if value.is_some() {
                    *value = Some(message);
                    return false;
                }
            }
            let slot = Arc::new(Mutex::new(Some(message)));
            *tail = Arc::downgrade(&slot);
            Item::Snapshot(slot)
        } else {
            *tail = Weak::new();
            Item::Reply(message)
        };
        self.tx.send(item).is_ok()
    }
}
impl Receiver {
    pub(super) fn try_recv(&self) -> Result<Value, mpsc::TryRecvError> {
        match self.0.try_recv()? {
            Item::Reply(value) => Ok(value),
            Item::Snapshot(slot) => slot
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
                .ok_or(mpsc::TryRecvError::Empty),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn slow_window_keeps_latest_snapshot_and_all_command_replies_in_order() {
        let (tx, rx) = channel();
        let update = |n| json!({"seq":0,"data":{"recording":{"frames":n}}});
        for i in 0..1000 {
            assert_eq!(tx.push(update(i)), i == 0);
        }
        let reply = json!({"seq":8,"data":{"recording":{}}});
        let saved = json!({"seq":0,"data":{"library":{"saved":true}}});
        for msg in [reply.clone(), saved.clone(), update(1000)] {
            assert!(tx.push(msg));
        }
        for msg in [update(999), reply, saved, update(1000)] {
            assert_eq!(rx.try_recv().unwrap(), msg);
        }
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn shutdown_unblocks_a_worker_with_a_full_mailbox() {
        let (tx, rx) = channel();
        for seq in 1..=96 {
            assert!(tx.push(json!({"seq":seq})));
        }
        let last = std::thread::spawn(move || tx.push(json!({"seq":97})));
        drop(rx);
        assert!(!last.join().unwrap());
    }
}
