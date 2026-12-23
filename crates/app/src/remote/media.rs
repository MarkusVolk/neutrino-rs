//! The folders for media, for the tools of the assistants: nothing outside them is named or played.

use super::Remote;
use super::tools::{Told, late, text};
use crate::media::{Kind, Track};
use nn_config::table;
use nn_web::tv::Recordings as _;
use serde_json::{Map, Value};
use std::fs;
use std::path::PathBuf;

struct Wanted {
    /// Both without links.
    folder: PathBuf,
    path: PathBuf,
}

impl Remote {
    fn media_path(&self, input: &Map<String, Value>) -> Result<Wanted, String> {
        let (name, below) = (text(input, "folder"), text(input, "path"));
        let setting = match name {
            "movies" => table::NETWORK_NFS_MOVIEDIR,
            "music" => table::NETWORK_NFS_AUDIOPLAYERDIR,
            "pictures" => table::NETWORK_NFS_PICTUREDIR,
            "recordings" => table::NETWORK_NFS_RECORDINGDIR,
            _ => return Err("the folder is movies, music, pictures or recordings".into()),
        };
        let folder: String = self.ask(move |host| host.settings().get(setting)).ok_or_else(late)?;
        let folder = fs::canonicalize(&folder).map_err(|_| format!("the {name} folder {folder} is not there"))?;
        let path = fs::canonicalize(folder.join(below.trim_start_matches('/')))
            .map_err(|_| format!("no {below} in the {name} folder"))?;
        if !path.starts_with(&folder) {
            return Err(format!("that is outside the {name} folder"));
        }
        Ok(Wanted { folder, path })
    }

    pub(super) fn list_media(&self, input: &Map<String, Value>) -> Told {
        let wanted = self.media_path(input)?;
        let entries = fs::read_dir(&wanted.path).map_err(|_| "that is not a folder")?;
        let (mut folders, mut files) = (Vec::new(), Vec::new());
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let real = fs::canonicalize(entry.path()).ok().filter(|path| path.starts_with(&wanted.folder));
            let Some(real) = real.filter(|_| !name.starts_with('.')) else { continue };
            if real.is_dir() {
                folders.push(name + "/");
            } else if real.is_file() && Kind::of(&entry.path()).is_some() {
                files.push(name);
            }
        }
        folders.sort();
        files.sort();
        let below = text(input, "path");
        let mut said = format!("{}{}{below}:\n", text(input, "folder"), if below.is_empty() { "" } else { "/" });
        if folders.is_empty() && files.is_empty() {
            said.push_str("(no folders and no media files)\n");
        }
        for name in folders.iter().chain(&files) {
            said.push_str(name);
            said.push('\n');
        }
        Ok(said)
    }

    pub(super) fn play_media(&self, input: &Map<String, Value>) -> Told {
        let path = self.media_path(input)?.path;
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let kind = Kind::of(&path).filter(|_| path.is_file());
        let kind = kind.ok_or_else(|| format!("{name} is no video, audio or picture file"))?;
        if self.is_playing() {
            return Err("the box plays something already".into());
        }
        let track = Track::file(&path);
        self.act(move |state| ((), state.play_track(kind, track))).ok_or_else(late)?;
        Ok(format!("{} {name}", if kind == Kind::Picture { "shows" } else { "plays" }))
    }
}
