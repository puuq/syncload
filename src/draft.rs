use std::env;
use std::fs::{self, File};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    pub video: Option<PathBuf>,
    // Pre-fill platform editors when opening drafts saved before per-platform settings.
    pub title: String,
    pub caption: String,
    pub youtube: Option<crate::youtube::Options>,
    pub tiktok: Option<crate::tiktok::Options>,
    pub instagram: Option<crate::meta::Options>,
    pub facebook: Option<crate::meta::Options>,
    pub publish: Option<PublishSettings>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PublishSettings {
    pub schedule: bool,
    pub local_time: String,
}

impl Draft {
    pub fn publish_settings(&self) -> PublishSettings {
        self.publish.clone().unwrap_or_else(|| {
            self.youtube
                .as_ref()
                .map_or_else(PublishSettings::default, |options| PublishSettings {
                    schedule: options.schedule,
                    local_time: options.publish_time.clone(),
                })
        })
    }

    pub fn is_empty(&self) -> bool {
        self.video.is_none()
            && self.title.is_empty()
            && self.caption.is_empty()
            && self.youtube.is_none()
            && self.tiktok.is_none()
            && self.instagram.is_none()
            && self.facebook.is_none()
            && self.publish.is_none()
    }
}

pub fn storage_path() -> io::Result<PathBuf> {
    if let Some(directory) = env::var_os("SYNCLOAD_DATA_DIR") {
        let directory = PathBuf::from(directory);
        if !directory.is_absolute() {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "SYNCLOAD_DATA_DIR must be an absolute path",
            ));
        }
        return Ok(directory.join("draft.json"));
    }

    let project = ProjectDirs::from("com", "Quup Studios", "SyncLoad")
        .ok_or_else(|| io::Error::new(ErrorKind::NotFound, "app data folder is unavailable"))?;
    Ok(project.data_local_dir().join("draft.json"))
}

pub fn load(path: &Path) -> io::Result<Option<Draft>> {
    match File::open(path) {
        Ok(file) => serde_json::from_reader(file)
            .map(Some)
            .map_err(io::Error::other),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub fn save(path: &Path, draft: &Draft) -> io::Result<()> {
    let directory = path
        .parent()
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "draft needs a parent directory"))?;
    fs::create_dir_all(directory)?;

    let file = NamedTempFile::new_in(directory)?;
    serde_json::to_writer_pretty(file.as_file(), draft).map_err(io::Error::other)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_again_restores_the_latest_draft() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("syncload").join("draft.json");
        assert!(load(&path)?.is_none());

        let mut draft = Draft {
            video: Some(temp.path().join("Sample video.mp4")),
            title: "First title".into(),
            caption: "First line\nSecond line".into(),
            ..Default::default()
        };
        save(&path, &draft)?;

        draft.title = "Updated title".into();
        save(&path, &draft)?;

        let loaded = load(&path)?.expect("a saved draft");
        assert_eq!(loaded.video, draft.video);
        assert_eq!(loaded.title, draft.title);
        assert_eq!(loaded.caption, draft.caption);
        Ok(())
    }
}
