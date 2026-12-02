//! A project is a self-contained folder: manifest, resampled source copies, cached analyses, takes.
//!
//! ```text
//! <dir>/project.toml        manifest
//! <dir>/sources/backing.wav f32, project rate
//! <dir>/sources/vocals.wav  f32, project rate
//! <dir>/sources/lyrics.lrc  time-coded lyrics, or lyrics.srt (optional)
//! <dir>/cache/reference.f0  reference contour (keyed by stem hash + analyzer version)
//! <dir>/cache/backing.f0    backing contour, once its pitch tools are on (same keying)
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

/// One of the song's two sources: the backing track or the vocal stem (the guide voice).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    Backing,
    #[serde(rename = "guide")]
    Vocals,
}

impl SourceKind {
    pub const ALL: [SourceKind; 2] = [SourceKind::Backing, SourceKind::Vocals];

    pub fn file(self) -> &'static str {
        match self {
            SourceKind::Backing => "sources/backing.wav",
            SourceKind::Vocals => "sources/vocals.wav",
        }
    }

    /// For import and error messages: "backing track", "vocal stem".
    pub fn label(self) -> &'static str {
        match self {
            SourceKind::Backing => "backing track",
            SourceKind::Vocals => "vocal stem",
        }
    }

    /// Its row in the takes list, and in take labels: "backing", "guide voice".
    pub fn name(self) -> &'static str {
        match self {
            SourceKind::Backing => "backing",
            SourceKind::Vocals => "guide voice",
        }
    }

    /// Short name for cache files.
    pub fn slug(self) -> &'static str {
        match self {
            SourceKind::Backing => "backing",
            SourceKind::Vocals => "vocals",
        }
    }
}

/// A source's row settings, as the takes list shows them (see [`Manifest::source_mix`]).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SourceMix {
    pub muted: bool,
    pub soloed: bool,
    pub volume_db: f32,
    /// Opt-in: show its contour, make a harmony or a tuned take from it.
    pub pitch_tools: bool,
    /// Its contour on the plot (with pitch tools on).
    pub show_contour: bool,
}

impl Default for SourceMix {
    /// Unmuted at 0 dB, no pitch tools: the backing as it always played.
    fn default() -> Self {
        Self {
            muted: false,
            soloed: false,
            volume_db: 0.0,
            pitch_tools: false,
            show_contour: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Guide {
    /// The guide voice row's M, inverted (`G` flips it).
    pub audible: bool,
    /// The guide voice row's volume.
    pub level_db: f32,
    #[serde(default)]
    pub soloed: bool,
    #[serde(default)]
    pub pitch_tools: bool,
    /// The raw reference contour under the note bars.
    #[serde(default = "yes")]
    pub show_contour: bool,
    /// Transposition of the displayed reference, in cents.
    pub offset_cents: i32,
    /// Take to sing against instead of the reference (harmonising on a take); `None` = guide.
    #[serde(default)]
    pub target_take: Option<u32>,
}

fn yes() -> bool {
    true
}

impl Default for Guide {
    fn default() -> Self {
        Self {
            audible: false,
            level_db: -6.0,
            soloed: false,
            pitch_tools: false,
            show_contour: true,
            offset_cents: 0,
            target_take: None,
        }
    }
}

/// What a harmony or a tuned take was made from: another take, or a source.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum TakeSource {
    /// A take id (older manifests have only these: `source = 3`).
    Take(u32),
    /// `source = "guide"` or `"backing"`.
    Track(SourceKind),
}

impl TakeSource {
    /// "take 3", "guide voice", "backing".
    pub fn name(self) -> String {
        match self {
            TakeSource::Take(id) => format!("take {id}"),
            TakeSource::Track(k) => k.name().to_string(),
        }
    }

    /// As a sentence starts: "Take 3", "The guide voice", "The backing".
    pub fn subject(self) -> String {
        match self {
            TakeSource::Take(id) => format!("Take {id}"),
            TakeSource::Track(k) => format!("The {}", k.name()),
        }
    }

    /// Inside a sentence: "take 3", "the guide voice", "the backing".
    pub fn object(self) -> String {
        match self {
            TakeSource::Take(id) => format!("take {id}"),
            TakeSource::Track(k) => format!("the {}", k.name()),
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
    /// What was snapped (it may have been deleted since).
    pub source: TakeSource,
    /// The tuning's scale, for the take label (the tuning itself holds the same one).
    pub scale: Scale,
}

/// Where a generated harmony take came from.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HarmonyOf {
    /// What was shifted.
    pub source: TakeSource,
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

    /// E.g. "tuned take 3 · A harmonic minor" or "tuned guide voice · A minor", for a tuned take.
    pub fn tuned_label(&self) -> Option<String> {
        self.tuned
            .as_ref()
            .map(|t| format!("tuned {} · {}", t.source.name(), t.scale.name()))
    }

    /// E.g. "3rd above take 2 · G major" or "3rd above guide voice · G major", for a harmony.
    pub fn harmony_label(&self) -> Option<String> {
        self.harmony.as_ref().map(|h| {
            format!(
                "{} {} · {}",
                h.key.steps_name(h.steps),
                h.source.name(),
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
    /// The backing row's settings (projects from before source rows: unmuted, 0 dB).
    #[serde(default)]
    pub backing_mix: SourceMix,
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

fn guide_mix(g: &Guide) -> SourceMix {
    SourceMix {
        muted: !g.audible,
        soloed: g.soloed,
        volume_db: g.level_db,
        pitch_tools: g.pitch_tools,
        show_contour: g.show_contour,
    }
}

impl Manifest {
    pub fn source(&self, kind: SourceKind) -> Option<&Source> {
        match kind {
            SourceKind::Backing => self.backing.as_ref(),
            SourceKind::Vocals => self.vocals.as_ref(),
        }
    }

    /// A source row's settings. The guide keeps its older fields: its M is `!audible` and its
    /// volume `level_db`, so projects saved before source rows sound as they did.
    pub fn source_mix(&self, kind: SourceKind) -> SourceMix {
        match kind {
            SourceKind::Backing => self.backing_mix,
            SourceKind::Vocals => guide_mix(&self.guide),
        }
    }

    /// The guide voice row as a new project has it (muted at −6 dB).
    pub fn default_guide_mix() -> SourceMix {
        guide_mix(&Guide::default())
    }

    pub fn set_source_mix(&mut self, kind: SourceKind, m: SourceMix) {
        match kind {
            SourceKind::Backing => self.backing_mix = m,
            SourceKind::Vocals => {
                let g = &mut self.guide;
                g.audible = !m.muted;
                g.soloed = m.soloed;
                g.level_db = m.volume_db;
                g.pitch_tools = m.pitch_tools;
                g.show_contour = m.show_contour;
            }
        }
    }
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
                backing_mix: SourceMix::default(),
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

    pub fn backing_cache(&self) -> PathBuf {
        self.dir.join("cache/backing.f0")
    }

    /// The cached contour of a source (the reference, for the vocal stem).
    pub fn contour_cache(&self, kind: SourceKind) -> PathBuf {
        match kind {
            SourceKind::Backing => self.backing_cache(),
            SourceKind::Vocals => self.reference_cache(),
        }
    }

    /// Removes a source from the project: its file, its practice-speed renders, its contour
    /// cache and its manifest entry. Its row settings go back to their defaults.
    pub fn remove_source(&mut self, kind: SourceKind) -> Result<()> {
        let file = self.manifest.source(kind).map(|s| s.file.clone());
        match kind {
            SourceKind::Backing => self.manifest.backing = None,
            SourceKind::Vocals => self.manifest.vocals = None,
        }
        let defaults = match kind {
            SourceKind::Backing => SourceMix::default(),
            SourceKind::Vocals => Manifest::default_guide_mix(),
        };
        self.manifest.set_source_mix(kind, defaults);
        self.save()?;
        let mut gone = vec![self.contour_cache(kind)];
        gone.extend(file.map(|f| self.path(&f)));
        let prefix = format!("stretch-{}-", kind.slug());
        if let Ok(entries) = std::fs::read_dir(self.dir.join("cache")) {
            gone.extend(
                entries
                    .flatten()
                    .filter(|e| e.file_name().to_string_lossy().starts_with(&prefix))
                    .map(|e| e.path()),
            );
        }
        for p in gone {
            if p.exists() {
                std::fs::remove_file(&p)
                    .with_context(|| format!("could not remove {}", p.display()))?;
            }
        }
        Ok(())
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
                source: TakeSource::Take(1),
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

    /// As written by `add-scale-tuning`: a recorded take, a tuned and a harmony take of it, the
    /// guide audible or not at its level, and no source row settings.
    fn legacy_manifest(audible: bool, level_db: f32) -> String {
        format!(
            "format_version = 1\nsample_rate = 48000\nnext_take_id = 4\n\n\
             [backing]\nfile = \"sources/backing.wav\"\noriginal_name = \"mix.wav\"\n\n\
             [guide]\naudible = {audible}\nlevel_db = {level_db:?}\noffset_cents = 0\n\n\
             [[takes]]\nid = 1\nstart_frame = 4800\nmuted = false\nsoloed = false\n\
             volume_db = 0.0\nvisible = true\n\n\
             [[takes]]\nid = 2\nstart_frame = 4800\nmuted = false\nsoloed = false\n\
             volume_db = 0.0\nvisible = true\n\n\
             [takes.tuned]\nsource = 1\n\n\
             [takes.tuned.scale]\ntonic = 9\nkind = \"natural_minor\"\n\n\
             [[takes]]\nid = 3\nstart_frame = 4800\nmuted = false\nsoloed = false\n\
             volume_db = 0.0\nvisible = true\n\n\
             [takes.harmony]\nsource = 1\nsteps = 2\n\n\
             [takes.harmony.key]\ntonic = 7\nkind = \"major\"\n"
        )
    }

    #[test]
    fn opens_projects_saved_before_source_rows() {
        let d = temp_dir("legacy-sources");
        for (audible, level) in [(false, -6.0f32), (true, -3.0)] {
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(MANIFEST), legacy_manifest(audible, level)).unwrap();
            let p = Project::open(&d).unwrap();
            let m = &p.manifest;
            assert_eq!(m.source_mix(SourceKind::Backing), SourceMix::default());
            assert!(!m.backing_mix.muted && m.backing_mix.volume_db == 0.0);
            let g = m.source_mix(SourceKind::Vocals);
            assert_eq!((g.muted, g.volume_db), (!audible, level));
            assert!(!g.soloed && !g.pitch_tools && g.show_contour);
            assert_eq!(
                p.take(2).unwrap().tuned.as_ref().unwrap().source,
                TakeSource::Take(1)
            );
            assert_eq!(
                p.take(2).unwrap().tuned_label().as_deref(),
                Some("tuned take 1 · A natural minor")
            );
            assert_eq!(
                p.take(3).unwrap().harmony_label().as_deref(),
                Some("3rd above take 1 · G major")
            );
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn source_settings_and_sources_round_trip() {
        use crate::pitch::harmony::ScaleKind;
        let d = temp_dir("source-mix");
        let mut p = Project::create(&d, 48_000).unwrap();
        let backing = SourceMix {
            volume_db: -8.0,
            pitch_tools: true,
            show_contour: false,
            ..SourceMix::default()
        };
        p.manifest.set_source_mix(SourceKind::Backing, backing);
        let guide = SourceMix {
            muted: false,
            soloed: true,
            volume_db: -2.5,
            pitch_tools: true,
            show_contour: false,
        };
        p.manifest.set_source_mix(SourceKind::Vocals, guide);
        p.manifest.takes.push(TakeEntry {
            tuned: Some(TunedFrom {
                source: TakeSource::Track(SourceKind::Vocals),
                scale: Scale::new(9, ScaleKind::NaturalMinor),
            }),
            ..TakeEntry::new(1, 0)
        });
        p.manifest.takes.push(TakeEntry {
            harmony: Some(HarmonyOf {
                source: TakeSource::Track(SourceKind::Backing),
                steps: 2,
                key: Scale::new(7, ScaleKind::Major),
            }),
            ..TakeEntry::new(2, 0)
        });
        p.save().unwrap();
        let text = std::fs::read_to_string(d.join(MANIFEST)).unwrap();
        assert!(text.contains("source = \"guide\""), "{text}");
        let q = Project::open(&d).unwrap();
        assert_eq!(q.manifest, p.manifest);
        assert_eq!(q.manifest.source_mix(SourceKind::Backing), backing);
        assert_eq!(q.manifest.source_mix(SourceKind::Vocals), guide);
        assert_eq!(
            q.take(1).unwrap().tuned_label().as_deref(),
            Some("tuned guide voice · A natural minor")
        );
        assert_eq!(
            q.take(2).unwrap().harmony_label().as_deref(),
            Some("3rd above backing · G major")
        );
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn removing_a_source_takes_its_files_and_settings() {
        let d = temp_dir("remove-source");
        let mut p = Project::create(&d, 48_000).unwrap();
        let src = |kind: SourceKind| Source {
            file: kind.file().into(),
            original_name: "x.wav".into(),
        };
        p.manifest.backing = Some(src(SourceKind::Backing));
        p.manifest.vocals = Some(src(SourceKind::Vocals));
        p.manifest.set_source_mix(
            SourceKind::Vocals,
            SourceMix {
                muted: false,
                soloed: true,
                volume_db: -1.0,
                pitch_tools: true,
                show_contour: false,
            },
        );
        p.manifest.guide.offset_cents = 300;
        for f in [
            "sources/backing.wav",
            "sources/vocals.wav",
            "cache/reference.f0",
            "cache/backing.f0",
            "cache/stretch-vocals-60.wav",
            "cache/stretch-vocals-60.key",
            "cache/stretch-backing-60.wav",
        ] {
            std::fs::write(d.join(f), b"x").unwrap();
        }
        p.remove_source(SourceKind::Vocals).unwrap();
        for gone in [
            "sources/vocals.wav",
            "cache/reference.f0",
            "cache/stretch-vocals-60.wav",
            "cache/stretch-vocals-60.key",
        ] {
            assert!(!d.join(gone).exists(), "{gone}");
        }
        for kept in [
            "sources/backing.wav",
            "cache/backing.f0",
            "cache/stretch-backing-60.wav",
        ] {
            assert!(d.join(kept).exists(), "{kept}");
        }
        let q = Project::open(&d).unwrap();
        assert!(q.manifest.vocals.is_none() && q.manifest.backing.is_some());
        assert_eq!(
            q.manifest.source_mix(SourceKind::Vocals),
            Manifest::default_guide_mix()
        );
        assert_eq!(q.manifest.guide.offset_cents, 300, "not a row setting");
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
