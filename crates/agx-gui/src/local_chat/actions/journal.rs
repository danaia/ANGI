//! What each change replaced, kept per account so that undo still works after the desktop restarts.
use super::Settings;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashSet, fs, io};

const FILE: &str = "local-chat-changes.json";
const KEEP: usize = 50;

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub(in crate::local_chat) struct Change {
    pub id: i32,
    pub text: String,
    pub before: Settings,
    pub after: Settings,
    #[serde(default)]
    pub undone: bool,
}

#[derive(Default, Deserialize, Serialize)]
pub(in crate::local_chat) struct Journal {
    pub changes: Vec<Change>,
}

impl Journal {
    /// Read every time: an account can have more than one desktop open.
    pub(in crate::local_chat) fn load() -> io::Result<Self> {
        let path = crate::settings::config_file(FILE).ok_or_else(|| io::Error::other("Home directory unavailable"))?;
        match fs::read(path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub(in crate::local_chat) fn save(&self) -> io::Result<()> {
        let path = crate::settings::config_file(FILE).ok_or_else(|| io::Error::other("Home directory unavailable"))?;
        crate::settings::write_private(&path, &serde_json::to_string(self)?)
    }

    pub(in crate::local_chat) fn add(&mut self, text: &str, now: &Settings, after: Settings) -> i32 {
        let id = self.changes.iter().map(|change| change.id).max().unwrap_or(0) + 1;
        let before =
            after.keys().map(|key| (key.clone(), now.get(key).cloned().unwrap_or(Value::Null))).collect();
        self.changes.push(Change { id, text: text.into(), before, after, undone: false });
        let extra = self.changes.len().saturating_sub(KEEP);
        self.changes.drain(..extra);
        id
    }

    pub(in crate::local_chat) fn last(&self) -> Option<&Change> {
        self.changes.iter().rev().find(|change| !change.undone)
    }

    /// Mark the changes in `ids` undone, newest first, and return what to restore. A setting that has been
    /// changed again since is left alone and counted, so undo never throws away something newer.
    pub(in crate::local_chat) fn undo(&mut self, ids: &[i32], now: &Settings) -> (Settings, usize) {
        let (mut now, mut restore, mut kept) = (now.clone(), Settings::new(), 0);
        let mut newer = HashSet::new();
        for change in self.changes.iter_mut().rev().filter(|change| !change.undone) {
            if !ids.contains(&change.id) {
                newer.extend(change.before.keys().cloned());
                continue;
            }
            let (mut left, mut blocked) = (0, false);
            for (key, before) in &change.before {
                // Reading the volume means asking the sound server, so it is simply put back.
                let same = now.get(key).unwrap_or(&Value::Null) == change.after.get(key).unwrap_or(&Value::Null);
                if (same || key == "volume") && !newer.contains(key) {
                    now.insert(key.clone(), before.clone());
                    restore.insert(key.clone(), before.clone());
                } else {
                    left += 1;
                    blocked |= newer.contains(key);
                }
            }
            kept += left;
            // One that a newer change covers completely can still be undone after that one.
            change.undone = left < change.before.len() || !blocked;
        }
        (restore, kept)
    }
}
