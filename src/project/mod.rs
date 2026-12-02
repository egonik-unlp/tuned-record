//! A project is a self-contained folder: manifest, resampled source copies, cached analyses, takes.
//!
//! ```text
//! <dir>/project.toml        manifest
//! <dir>/sources/backing.wav f32, project rate
//! <dir>/sources/vocals.wav  f32, project rate
//! <dir>/sources/lyrics.lrc  time-coded lyrics, or lyrics.srt (optional)
//! <dir>/cache/reference.f0  reference contour (keyed by stem hash + analyzer version)
//! <dir>/cache/stretch-<source>-<pct>.wav (+ .key)  a source rendered for a practice speed
//! <dir>/takes/take-NNN.wav  mono f32 + .f0 contour + .scores.json + .start sidecar
//!                           a tuned take adds .orig.wav + .orig.f0 (its own copy of the take it
//!                           was tuned from) and .tune.json (scale and notes); its .wav is the
//!                           current render
//! ```

pub mod audio_io;
pub mod export;
pub mod takes;
pub mod worker;

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::audio::speed::Ratio;
use crate::pitch::harmony::Scale;

pub const MANIFEST: &str = "project.toml";
/// Extensions of the files a take may have (`take-NNN.<ext>`).
pub const TAKE_FILES: [&str; 7] = [
    "wav",
    "f0",
    "scores.json",
    "start",
    "orig.wav",
    "orig.f0",
    "tune.json",
];
pub const FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Source {
    /// Path relative to the project folder.
    pub file: String,
    /// File name it was imported from (display only).
    pub original_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Guide {
    pub audible: bool,
    pub level_db: f32,
    /// Transposition of the displayed reference, in cents.
    pub offset_cents: i32,
    /// Take to sing against instead of the reference (harmonising on a take); `None` = guide.
    #[serde(default)]
    pub target_take: Option<u32>,
}

impl Default for Guide {
    fn default() -> Self {
        Self {
            audible: false,
            level_db: -6.0,
            offset_cents: 0,
            target_take: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TakeEntry {
    pub id: u32,
    /// Song frame of the take's first sample.
    pub start_frame: i64,
    pub muted: bool,
    pub soloed: bool,
    pub volume_db: f32,
    pub visible: bool,
    /// Set on a take made by pitch-shifting another into a harmony instead of being sung.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harmony: Option<HarmonyOf>,
    /// Set on a take made by snapping another to a scale; its notes are edited in tune mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tuned: Option<TunedFrom>,
}

/// Where a tuned take came from. Its notes live in `take-NNN.tune.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TunedFrom {
    /// The take that was snapped (it may have been deleted since).
    pub source: u32,
    /// The tuning's scale, for the take label (the tuning itself holds the same one).
    pub scale: Scale,
}

/// Where a generated harmony take came from.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HarmonyOf {
    /// The take that was shifted.
    pub source: u32,
    /// Scale degrees it was moved by (2 = a 3rd above, −4 = a 5th below).
    pub steps: i32,
    pub key: Scale,
}

impl TakeEntry {
    pub fn new(id: u32, start_frame: i64) -> Self {
        Self {
            id,
            start_frame,
            muted: false,
            soloed: false,
            volume_db: 0.0,
            visible: true,
            harmony: None,
            tuned: None,
        }
    }

    pub fn name(&self) -> String {
        format!("take {}", self.id)
    }

    /// E.g. "tuned take 3 · A harmonic minor", for a tuned take.
    pub fn tuned_label(&self) -> Option<String> {
        self.tuned
            .as_ref()
            .map(|t| format!("tuned take {} · {}", t.source, t.scale.name()))
    }

    /// E.g. "3rd above take 2 · G major", for a generated harmony.
    pub fn harmony_label(&self) -> Option<String> {
        self.harmony.as_ref().map(|h| {
            format!(
                "{} take {} · {}",
                h.key.steps_name(h.steps),
                h.source,
                h.key.name()
            )
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Manifest {
    pub format_version: u32,
    pub sample_rate: u32,
    pub backing: Option<Source>,
    pub vocals: Option<Source>,
    /// Time-coded lyrics (LRC or SRT), copied into `sources/`.
    #[serde(default)]
    pub lyrics: Option<Source>,
    #[serde(default)]
    pub guide: Guide,
    #[serde(default)]
    pub takes: Vec<TakeEntry>,
    #[serde(default = "first_id")]
    pub next_take_id: u32,
}

fn first_id() -> u32 {
    1
}

#[derive(Debug, Clone)]
pub struct Project {
    pub dir: PathBuf,
    pub manifest: Manifest,
}

impl Project {
    /// Creates a project in `dir`, which must be empty (or not exist yet).
    pub fn create(dir: &Path, sample_rate: u32) -> Result<Self> {
        if dir.exists() && std::fs::read_dir(dir)?.next().is_some() {
            bail!(
                "{} is not empty; choose an empty folder for a new project",
                dir.display()
            );
        }
        for sub in ["sources", "cache", "takes"] {
            std::fs::create_dir_all(dir.join(sub))?;
        }
        let p = Self {
            dir: dir.to_path_buf(),
            manifest: Manifest {
                format_version: FORMAT_VERSION,
                sample_rate,
                backing: None,
                vocals: None,
                lyrics: None,
                guide: Guide::default(),
                takes: Vec::new(),
                next_take_id: 1,
            },
        };
        p.save()?;
        Ok(p)
    }

    pub fn open(dir: &Path) -> Result<Self> {
        let path = dir.join(MANIFEST);
        let text = std::fs::read_to_string(&path).with_context(|| {
            format!("{} is not a project folder (no {MANIFEST})", dir.display())
        })?;
        let manifest: Manifest =
            toml::from_str(&text).with_context(|| format!("invalid {}", path.display()))?;
        if manifest.format_version > FORMAT_VERSION {
            bail!(
                "project was created by a newer version (format {})",
                manifest.format_version
            );
        }
        for sub in ["sources", "cache", "takes"] {
            std::fs::create_dir_all(dir.join(sub))?;
        }
        Ok(Self {
            dir: dir.to_path_buf(),
            manifest,
        })
    }

    /// Writes the manifest atomically (temp file + rename).
    pub fn save(&self) -> Result<()> {
        let tmp = self.dir.join(format!("{MANIFEST}.tmp"));
        std::fs::write(&tmp, toml::to_string_pretty(&self.manifest)?)?;
        std::fs::rename(&tmp, self.dir.join(MANIFEST))?;
        Ok(())
    }

    pub fn name(&self) -> String {
        self.dir
            .file_name()
            .map_or_else(|| "project".into(), |n| n.to_string_lossy().into_owned())
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.dir.join(rel)
    }

    /// Copies an LRC or SRT file into the project and records it in the manifest.
    pub fn import_lyrics(&mut self, from: &Path) -> Result<crate::lyrics::Lyrics> {
        let text =
            std::fs::read(from).with_context(|| format!("could not read {}", from.display()))?;
        let lyrics = crate::lyrics::parse(&String::from_utf8_lossy(&text));
        if lyrics.lines.is_empty() {
            bail!(
                "{} has no time-coded lines ([mm:ss.xx] text)",
                from.display()
            );
        }
        let ext = if String::from_utf8_lossy(&text).contains("-->") {
            "srt"
        } else {
            "lrc"
        };
        let file = format!("sources/lyrics.{ext}");
        if let Some(old) = &self.manifest.lyrics {
            let _ = std::fs::remove_file(self.path(&old.file));
        }
        std::fs::write(self.path(&file), &text)?;
        self.manifest.lyrics = Some(Source {
            file,
            original_name: from
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
        });
        self.save()?;
        Ok(lyrics)
    }

    pub fn load_lyrics(&self) -> Option<crate::lyrics::Lyrics> {
        let src = self.manifest.lyrics.as_ref()?;
        let text = std::fs::read(self.path(&src.file)).ok()?;
        Some(crate::lyrics::parse(&String::from_utf8_lossy(&text)))
    }

    pub fn reference_cache(&self) -> PathBuf {
        self.dir.join("cache/reference.f0")
    }

    /// Where a source rendered for a practice speed is cached; its key sits next to it (`.key`).
    pub fn stretch_cache(&self, source: &str, speed: Ratio) -> PathBuf {
        self.dir
            .join(format!("cache/stretch-{source}-{}.wav", speed.percent()))
    }

    pub fn takes_dir(&self) -> PathBuf {
        self.dir.join("takes")
    }

    pub fn take_wav(&self, id: u32) -> PathBuf {
        takes::take_path(&self.takes_dir(), id, "wav")
    }

    pub fn take_file(&self, id: u32, ext: &str) -> PathBuf {
        takes::take_path(&self.takes_dir(), id, ext)
    }

    pub fn take(&self, id: u32) -> Option<&TakeEntry> {
        self.manifest.takes.iter().find(|t| t.id == id)
    }

    pub fn take_mut(&mut self, id: u32) -> Option<&mut TakeEntry> {
        self.manifest.takes.iter_mut().find(|t| t.id == id)
    }

    /// Removes a take and its files.
    pub fn delete_take(&mut self, id: u32) -> Result<()> {
        self.manifest.takes.retain(|t| t.id != id);
        self.save()?;
        for ext in TAKE_FILES {
            let p = self.take_file(id, ext);
            if p.exists() {
                std::fs::remove_file(p)?;
            }
        }
        Ok(())
    }

    /// Adds manifest entries for take WAVs that have none (e.g. after a crash before the manifest
    /// was saved). Returns the recovered ids.
    pub fn recover_orphan_takes(&mut self) -> Result<Vec<u32>> {
        let mut recovered = Vec::new();
        for (id, path) in takes::list_take_wavs(&self.takes_dir())? {
            if self.take(id).is_none() {
                let start = takes::read_start_sidecar(&path.with_extension("start")).unwrap_or(0);
                self.manifest.takes.push(TakeEntry::new(id, start));
                recovered.push(id);
            }
            self.manifest.next_take_id = self.manifest.next_take_id.max(id + 1);
        }
        if !recovered.is_empty() {
            self.manifest.takes.sort_by_key(|t| t.id);
            self.save()?;
        }
        Ok(recovered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn temp_dir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("tuned-record-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn create_save_reopen() {
        let d = temp_dir("manifest");
        let mut p = Project::create(&d, 48_000).unwrap();
        assert!(d.join(MANIFEST).exists());
        p.manifest.guide.offset_cents = 400;
        p.manifest.takes.push(TakeEntry {
            volume_db: -3.0,
            ..TakeEntry::new(1, 4800)
        });
        p.manifest.takes.push(TakeEntry {
            harmony: Some(HarmonyOf {
                source: 1,
                steps: 2,
                key: Scale::new(7, crate::pitch::harmony::ScaleKind::Major),
            }),
            ..TakeEntry::new(2, 4800)
        });
        p.save().unwrap();
        let q = Project::open(&d).unwrap();
        assert_eq!(q.manifest, p.manifest);
        assert!(
            Project::create(&d, 48_000).is_err(),
            "non-empty folder must be refused"
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn opens_harmony_takes_saved_before_scale_kinds() {
        // As written by the first harmony version: the key as `{ tonic, minor }`.
        let d = temp_dir("legacy-key");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join(MANIFEST),
            "format_version = 1\nsample_rate = 48000\nnext_take_id = 3\n\n\
             [[takes]]\nid = 2\nstart_frame = 4800\nmuted = false\nsoloed = false\n\
             volume_db = 0.0\nvisible = true\n\n\
             [takes.harmony]\nsource = 1\nsteps = 2\n\n\
             [takes.harmony.key]\ntonic = 9\nminor = true\n",
        )
        .unwrap();
        let p = Project::open(&d).unwrap();
        let h = p.take(2).unwrap().harmony.as_ref().unwrap();
        assert_eq!(
            h.key,
            Scale::new(9, crate::pitch::harmony::ScaleKind::NaturalMinor)
        );
        assert_eq!(
            p.take(2).unwrap().harmony_label().as_deref(),
            Some("3rd above take 1 · A natural minor")
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn open_rejects_non_project() {
        let d = temp_dir("notproject");
        std::fs::create_dir_all(&d).unwrap();
        assert!(Project::open(&d).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn recovers_orphan_take() {
        let d = temp_dir("orphan");
        let mut p = Project::create(&d, 48_000).unwrap();
        audio_io::write_wav(
            &p.take_wav(3),
            &crate::audio::mixer::Audio::mono(vec![0.1; 100]),
            48_000,
        )
        .unwrap();
        takes::write_start_sidecar(&p.take_file(3, "start"), 9600).unwrap();
        assert_eq!(p.recover_orphan_takes().unwrap(), vec![3]);
        assert_eq!(p.take(3).unwrap().start_frame, 9600);
        assert_eq!(p.manifest.next_take_id, 4);
        std::fs::remove_dir_all(d).unwrap();
    }
}
