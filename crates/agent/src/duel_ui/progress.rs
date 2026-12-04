use crate::duel::{self, Drill};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

// A separate immutable file for each missed setup lets two Coach windows record
// different misses without overwriting a shared profile. Opening practice is read-only.
pub(super) struct Misses {
    directory: Option<PathBuf>,
    pub lessons: Vec<Drill>,
    pub error: Option<String>,
}

impl Misses {
    pub fn load(directory: Option<PathBuf>) -> Self {
        let mut this = Self {
            directory,
            lessons: Vec::new(),
            error: None,
        };
        if let Some(path) = &this.directory {
            match Self::read(path, &mut this.lessons) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => {
                    this.error = Some(format!("Couldn’t load all missed lessons: {error}"))
                }
            }
        }
        this
    }

    fn read(path: &Path, lessons: &mut Vec<Drill>) -> io::Result<()> {
        let mut entries = fs::read_dir(path)?.collect::<io::Result<Vec<_>>>()?;
        entries.sort_by_key(|entry| entry.file_name());
        let mut invalid = None;
        for entry in entries {
            let file = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !name.starts_with("miss-v1-") || !name.ends_with(".json") {
                continue;
            }
            let result = fs::read(&file).and_then(|bytes| {
                let round: Drill = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
                if duel::skill_mana(round.matchup, round.skill_rank).is_none()
                    || !(1..=30).contains(&round.level)
                    || !(1..=30).contains(&round.enemy_level)
                {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "unsupported hero level or ability rank",
                    ));
                }
                Ok(round)
            });
            match result {
                Ok(round) => lessons.push(round),
                Err(error) => {
                    invalid = Some(io::Error::new(error.kind(), format!("{name}: {error}")))
                }
            }
        }
        invalid.map_or(Ok(()), Err)
    }

    pub fn remember(&mut self, round: Drill) {
        if !self.lessons.contains(&round) {
            self.lessons.push(round);
        }
        if let Some(dir) = &self.directory {
            if let Err(error) = Self::write(dir, &round) {
                self.error = Some(format!(
                    "Missed lesson kept for this session. Couldn’t save it: {error}"
                ));
            }
        }
    }

    fn write(dir: &Path, round: &Drill) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        let bytes = serde_json::to_vec(round).map_err(io::Error::other)?;
        let key = format!("{:x}", Sha256::digest(&bytes));
        let complete = dir.join(format!("miss-v1-{key}.json"));
        if fs::read(&complete).is_ok_and(|existing| existing == bytes) {
            return Ok(());
        }
        let temporary = dir.join(format!(".miss-{}-{key}.tmp", std::process::id()));
        let staged = (|| {
            let mut file = fs::File::create(&temporary)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temporary, &complete)
        })();
        if staged.is_err() {
            let _ = fs::remove_file(&temporary);
            if fs::read(complete).is_ok_and(|existing| existing == bytes) {
                return Ok(());
            }
        }
        staged
    }
}
