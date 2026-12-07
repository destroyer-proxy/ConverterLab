use crate::queue::Job;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Settings {
    pub version: u32,
    pub theme: String,
    pub language: String,
    pub output_dir: Option<PathBuf>,
    pub download_dir: Option<PathBuf>,
    pub download_concurrency: usize,
    pub download_quality: String,
    pub concurrency: usize,
    pub metadata: String,
    pub history_limit: usize,
    pub collision: String,
    pub preset: String,
    pub hardware_acceleration: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: 1,
            theme: "system".into(),
            language: "en".into(),
            output_dir: None,
            download_dir: None,
            download_concurrency: 2,
            download_quality: "best".into(),
            concurrency: 2,
            metadata: "remove".into(),
            history_limit: 50,
            collision: "rename".into(),
            preset: "balanced".into(),
            hardware_acceleration: false,
        }
    }
}

impl Settings {
    pub(crate) fn validate(&self) -> Result<(), String> {
        let valid = self.version == 1
            && matches!(self.theme.as_str(), "light" | "dark" | "system")
            && matches!(self.language.as_str(), "en" | "tr")
            && (1..=8).contains(&self.concurrency)
            && (1..=4).contains(&self.download_concurrency)
            && matches!(
                self.download_quality.as_str(),
                "best" | "2160" | "1440" | "1080" | "720" | "480" | "360"
            )
            && matches!(self.metadata.as_str(), "remove" | "preserve")
            && self.history_limit <= 500
            && matches!(self.collision.as_str(), "rename" | "skip")
            && matches!(
                self.preset.as_str(),
                "original" | "high" | "balanced" | "small" | "custom"
            )
            && !self.hardware_acceleration;
        if valid {
            Ok(())
        } else {
            Err("One or more settings are outside the supported range.".into())
        }
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Saved {
    pub settings: Settings,
    pub history: Vec<Job>,
}

impl Saved {
    pub(crate) fn load(path: &Path) -> Self {
        let Ok(file) = fs::File::open(path) else {
            return Self::default();
        };
        let parsed = serde_json::from_reader::<_, Self>(file.take(8 * 1024 * 1024));
        if let Ok(mut saved) = parsed
            && saved.settings.validate().is_ok()
        {
            saved.history.retain(|job| job.status.is_terminal());
            saved.history.truncate(saved.settings.history_limit);
            return saved;
        }
        let backup = path.with_file_name(format!("settings-{}.bak", now_millis()));
        let _ = fs::rename(path, backup);
        Self::default()
    }

    pub(crate) fn write(&self, path: &Path) -> io::Result<()> {
        let directory = path
            .parent()
            .ok_or_else(|| io::Error::other("Invalid settings path"))?;
        fs::create_dir_all(directory)?;
        let mut output = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer(output.as_file_mut(), self)?;
        output.flush()?;
        output.as_file().sync_all()?;
        output.persist(path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip_and_corrupt_file_recovery() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        let saved = Saved {
            settings: Settings {
                language: "tr".into(),
                history_limit: 0,
                ..Settings::default()
            },
            history: Vec::new(),
        };
        saved.write(&path).unwrap();
        assert_eq!(Saved::load(&path).settings.language, "tr");
        fs::write(&path, "{oops").unwrap();
        assert_eq!(Saved::load(&path).settings.language, "en");
        assert!(fs::read_dir(directory.path()).unwrap().any(|entry| {
            entry
                .unwrap()
                .path()
                .extension()
                .is_some_and(|extension| extension == "bak")
        }));
    }
}
