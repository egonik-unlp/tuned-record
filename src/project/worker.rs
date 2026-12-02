//! Background jobs (one at a time, in order): loading projects, importing sources, pitch
//! analysis, export. Results come back as [`WorkerEvent`]s.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, Sender};

pub use super::SourceKind;
use super::audio_io::{load_for_project, read_wav, write_wav};
use super::export::{ExportInput, ExportReport, export};
use super::{HarmonyOf, Project, Source, TakeEntry, TakeSource, TunedFrom, takes};
use crate::audio::mixer::Audio;
use crate::audio::speed::Ratio;
use crate::audio::stretch::{self, STRETCHER_VERSION};
use crate::feedback::PhraseScore;
use crate::pitch::contour::Contour;
use crate::pitch::harmony::{Scale, shift_at, shift_curve};
use crate::pitch::offline::{ANALYZER_VERSION, analyse};
use crate::pitch::tune::{ShiftCurve, Tuning};

/// Which speed request a stretch job belongs to: the app bumps `current` whenever another speed
/// is chosen, and jobs of an older generation stop (or are skipped) without a result.
#[derive(Clone)]
pub struct StretchTicket {
    pub generation: u64,
    pub current: Arc<AtomicU64>,
}

impl StretchTicket {
    pub fn is_current(&self) -> bool {
        self.current.load(Relaxed) == self.generation
    }
}

pub enum Job {
    Open {
        dir: PathBuf,
    },
    Import {
        kind: SourceKind,
        from: PathBuf,
        project_dir: PathBuf,
        rate: u32,
    },
    AnalyseReference {
        audio: Arc<Audio>,
        rate: u32,
        cache: PathBuf,
        hash: [u8; 32],
    },
    /// The backing's contour, for its pitch tools: from `cache` when it matches `source` (the
    /// backing file in the project), else analysed (on the mono downmix) and cached.
    AnalyseBacking {
        audio: Arc<Audio>,
        source: PathBuf,
        cache: PathBuf,
        rate: u32,
    },
    LoadTake {
        id: u32,
        wav: PathBuf,
    },
    AnalyseTake {
        id: u32,
        audio: Arc<Audio>,
        rate: u32,
        start_frame: i64,
        f0_path: PathBuf,
    },
    Export {
        input: ExportInput,
        dir: PathBuf,
    },
    /// Pitch-shifts `source` (a take, or a source downmixed to mono) into a harmony saved as take
    /// `id` in `project_dir`: each of its notes moves `steps` scale degrees within `key`.
    Harmonise {
        id: u32,
        source: TakeSource,
        audio: Arc<Audio>,
        contour: Contour,
        key: Scale,
        steps: i32,
        rate: u32,
        start_frame: i64,
        project_dir: PathBuf,
    },
    /// Snaps `source` to `scale` into a new tuned take `id` in `project_dir`, with its own mono
    /// copy of the source's audio and contour (`.orig.wav`, `.orig.f0`) and its notes
    /// (`.tune.json`).
    Tune {
        id: u32,
        source: TakeSource,
        audio: Arc<Audio>,
        contour: Contour,
        scale: Scale,
        rate: u32,
        start_frame: i64,
        project_dir: PathBuf,
    },
    /// Re-renders song frames `[region.0, region.1)` of tuned take `id` from its original with
    /// `curve`, spliced into its current `render`, and writes the result to `wav` unless a newer
    /// edit has made `ticket` stale meanwhile. Runs on the tune renderer thread.
    Retune {
        id: u32,
        ticket: StretchTicket,
        region: (i64, i64),
        curve: ShiftCurve,
        orig: Arc<Audio>,
        render: Arc<Audio>,
        start_frame: i64,
        rate: u32,
        wav: PathBuf,
    },
    /// Reads a tuned take's original audio (`.orig.wav`) for editing it.
    LoadOriginal {
        id: u32,
        path: PathBuf,
    },
    /// Renders a source for a practice speed, or loads it from the cache when the key matches.
    /// `part` (index, count) places this source within the speed's progress.
    Stretch {
        kind: SourceKind,
        audio: Arc<Audio>,
        /// The source file in the project, hashed for the cache key.
        source: PathBuf,
        cache: PathBuf,
        rate: u32,
        speed: Ratio,
        part: (usize, usize),
        ticket: StretchTicket,
    },
}

pub struct LoadedTake {
    pub entry: TakeEntry,
    pub audio: Arc<Audio>,
    pub contour: Option<Contour>,
    pub scores: Vec<PhraseScore>,
    /// A tuned take's notes and the contour of its original.
    pub tune: Option<(Tuning, Contour)>,
}

pub struct LoadedProject {
    pub project: Project,
    pub backing: Option<Arc<Audio>>,
    pub vocals: Option<(Arc<Audio>, [u8; 32])>,
    /// Cached reference contour, if still valid for the stem.
    pub reference: Option<Contour>,
    pub takes: Vec<LoadedTake>,
    pub recovered: Vec<u32>,
}

pub enum WorkerEvent {
    Progress {
        label: String,
        fraction: f32,
    },
    Opened(Result<Box<LoadedProject>, String>),
    Imported {
        kind: SourceKind,
        audio: Arc<Audio>,
        source: Source,
        hash: [u8; 32],
    },
    ReferenceReady(Contour),
    /// The backing's contour; `audio` is the backing it was made for.
    BackingAnalysed {
        audio: Arc<Audio>,
        result: Result<Contour, String>,
    },
    TakeLoaded {
        id: u32,
        audio: Arc<Audio>,
    },
    TakeAnalysed {
        id: u32,
        contour: Contour,
    },
    Exported(Result<ExportReport, String>),
    /// A harmony take is on disk (`entry` not yet in the manifest).
    Harmonised {
        project_dir: PathBuf,
        entry: TakeEntry,
        audio: Arc<Audio>,
    },
    /// A tuned take is on disk (`entry` not yet in the manifest).
    Tuned {
        project_dir: PathBuf,
        entry: TakeEntry,
        audio: Arc<Audio>,
        orig: Arc<Audio>,
        orig_contour: Contour,
        tuning: Tuning,
    },
    /// A region re-render of tuned take `id` for edit `generation` finished (or failed, or was
    /// cancelled by a newer edit).
    Retuned {
        id: u32,
        ticket: StretchTicket,
        result: Result<Arc<Audio>, String>,
    },
    OriginalLoaded {
        id: u32,
        path: PathBuf,
        result: Result<Arc<Audio>, String>,
    },
    StretchProgress {
        speed: Ratio,
        generation: u64,
        fraction: f32,
    },
    Stretched {
        kind: SourceKind,
        speed: Ratio,
        generation: u64,
        result: Result<Arc<Audio>, String>,
    },
    Error(String),
    Idle,
}

pub fn spawn(jobs: Receiver<Job>, events: Sender<WorkerEvent>, notify: impl Fn() + Send + 'static) {
    spawn_named("worker", true, jobs, events, notify);
}

/// A second worker for tune edits ([`Job::Retune`], [`Job::LoadOriginal`]), so they are heard
/// within about a second even while the main worker analyses or renders a practice speed. It
/// reports no progress and no `Idle`.
pub fn spawn_tune_renderer(
    jobs: Receiver<Job>,
    events: Sender<WorkerEvent>,
    notify: impl Fn() + Send + 'static,
) {
    spawn_named("tune-render", false, jobs, events, notify);
}

fn spawn_named(
    name: &str,
    report_idle: bool,
    jobs: Receiver<Job>,
    events: Sender<WorkerEvent>,
    notify: impl Fn() + Send + 'static,
) {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let ev = |e: WorkerEvent| {
                let _ = events.send(e);
                notify();
            };
            for job in jobs.iter() {
                run(job, &ev);
                if report_idle && jobs.is_empty() {
                    ev(WorkerEvent::Idle);
                }
            }
        })
        .expect("spawn worker thread");
}

fn run(job: Job, ev: &dyn Fn(WorkerEvent)) {
    match job {
        Job::Open { dir } => ev(WorkerEvent::Opened(
            open(&dir, ev).map(Box::new).map_err(|e| format!("{e:#}")),
        )),
        Job::Import {
            kind,
            from,
            project_dir,
            rate,
        } => match import(kind, &from, &project_dir, rate, ev) {
            Ok((audio, source, hash)) => ev(WorkerEvent::Imported {
                kind,
                audio,
                source,
                hash,
            }),
            Err(e) => ev(WorkerEvent::Error(format!(
                "Could not import {}: {e:#}",
                from.display()
            ))),
        },
        Job::AnalyseReference {
            audio,
            rate,
            cache,
            hash,
        } => {
            let mono = audio.to_mono();
            let mut c = analyse(&mono, rate, 0, |f| {
                ev(WorkerEvent::Progress {
                    label: "Analysing vocal stem".into(),
                    fraction: f,
                })
            });
            c.source_hash = hash;
            if let Err(e) = c.save(&cache) {
                ev(WorkerEvent::Error(format!(
                    "Could not cache the reference analysis: {e}"
                )));
            }
            ev(WorkerEvent::ReferenceReady(c));
        }
        Job::AnalyseBacking {
            audio,
            source,
            cache,
            rate,
        } => {
            let result = analyse_backing(&audio, &source, &cache, rate, ev)
                .map_err(|e| format!("Could not analyse the backing's pitch: {e:#}"));
            ev(WorkerEvent::BackingAnalysed { audio, result });
        }
        Job::LoadTake { id, wav } => match read_wav(&wav) {
            Ok((a, _)) => ev(WorkerEvent::TakeLoaded {
                id,
                audio: Arc::new(a),
            }),
            Err(e) => ev(WorkerEvent::Error(format!(
                "Could not load take {id}: {e:#}"
            ))),
        },
        Job::AnalyseTake {
            id,
            audio,
            rate,
            start_frame,
            f0_path,
        } => {
            let c = analyse(&audio.to_mono(), rate, start_frame, |f| {
                ev(WorkerEvent::Progress {
                    label: format!("Analysing take {id}"),
                    fraction: f,
                })
            });
            if let Err(e) = c.save(&f0_path) {
                ev(WorkerEvent::Error(format!(
                    "Could not save take {id} contour: {e}"
                )));
            }
            ev(WorkerEvent::TakeAnalysed { id, contour: c });
        }
        Job::Stretch {
            kind,
            audio,
            source,
            cache,
            rate,
            speed,
            part,
            ticket,
        } => {
            if !ticket.is_current() {
                return;
            }
            let generation = ticket.generation;
            let progress = |f: f32| {
                ev(WorkerEvent::StretchProgress {
                    speed,
                    generation,
                    fraction: (part.0 as f32 + f) / part.1.max(1) as f32,
                })
            };
            let result = match stretched(&audio, &source, &cache, rate, speed, &ticket, &progress) {
                Ok(Some(a)) => Ok(a),
                Ok(None) => return, // cancelled
                Err(e) => Err(format!("Could not prepare the {}: {e:#}", kind.label())),
            };
            ev(WorkerEvent::Stretched {
                kind,
                speed,
                generation,
                result,
            });
        }
        Job::Harmonise {
            id,
            source,
            audio,
            contour,
            key,
            steps,
            rate,
            start_frame,
            project_dir,
        } => {
            let audio = mono(audio);
            let label = format!(
                "Making take {id}: {} {}",
                key.steps_name(steps),
                source.name()
            );
            let r = harmonise(&audio, &contour, key, steps, rate, |f| {
                ev(WorkerEvent::Progress {
                    label: label.clone(),
                    fraction: f,
                })
            })
            .and_then(|out| {
                let dir = project_dir.join("takes");
                takes::write_start_sidecar(&takes::take_path(&dir, id, "start"), start_frame)?;
                write_wav(&takes::take_path(&dir, id, "wav"), &out, rate)?;
                Ok(out)
            });
            match r {
                Ok(out) => ev(WorkerEvent::Harmonised {
                    project_dir,
                    entry: TakeEntry {
                        harmony: Some(HarmonyOf { source, steps, key }),
                        ..TakeEntry::new(id, start_frame)
                    },
                    audio: Arc::new(out),
                }),
                Err(e) => ev(WorkerEvent::Error(format!(
                    "Could not make a harmony from {}: {e:#}",
                    source.object()
                ))),
            }
        }
        Job::Tune {
            id,
            source,
            audio,
            contour,
            scale,
            rate,
            start_frame,
            project_dir,
        } => {
            let audio = mono(audio);
            let label = format!("Tuning {} → take {id}", source.name());
            let dir = project_dir.join("takes");
            let path = |ext| takes::take_path(&dir, id, ext);
            let r = (|| {
                let notes = crate::feedback::notes(&contour, rate);
                anyhow::ensure!(!notes.is_empty(), "it has no sung notes to tune");
                let tuning = Tuning::snap(&notes, scale);
                write_wav(&path("orig.wav"), &audio, rate)?;
                contour.save(&path("orig.f0"))?;
                takes::save_tuning(&path("tune.json"), &tuning)?;
                takes::write_start_sidecar(&path("start"), start_frame)?;
                let out = render_tuning(&audio, &contour, &tuning, start_frame, rate, |f| {
                    ev(WorkerEvent::Progress {
                        label: label.clone(),
                        fraction: f,
                    })
                })?;
                write_wav(&path("wav"), &out, rate)?;
                Ok((tuning, out))
            })();
            match r {
                Ok((tuning, out)) => ev(WorkerEvent::Tuned {
                    project_dir,
                    entry: TakeEntry {
                        tuned: Some(TunedFrom { source, scale }),
                        ..TakeEntry::new(id, start_frame)
                    },
                    audio: Arc::new(out),
                    orig: audio,
                    orig_contour: contour,
                    tuning,
                }),
                Err(e) => {
                    for ext in super::TAKE_FILES {
                        let _ = std::fs::remove_file(path(ext));
                    }
                    ev(WorkerEvent::Error(format!(
                        "Could not tune {}: {e:#}",
                        source.object()
                    )))
                }
            }
        }
        Job::Retune {
            id,
            ticket,
            region,
            curve,
            orig,
            render,
            start_frame,
            rate,
            wav,
        } => {
            let result = retune(&orig, &render, &curve, region, start_frame, rate, &ticket)
                .and_then(|out| {
                    // A newer edit is on its way: its render writes the file.
                    if ticket.is_current() {
                        write_wav_atomic(&wav, &out, rate)?;
                    }
                    Ok(Arc::new(out))
                })
                .map_err(|e| format!("{e:#}"));
            ev(WorkerEvent::Retuned { id, ticket, result });
        }
        Job::LoadOriginal { id, path } => ev(WorkerEvent::OriginalLoaded {
            id,
            result: read_wav(&path)
                .map(|(a, _)| Arc::new(a))
                .map_err(|e| format!("{e:#}")),
            path,
        }),
        Job::Export { input, dir } => {
            let r = export(&input, &dir, |f| {
                ev(WorkerEvent::Progress {
                    label: "Exporting".into(),
                    fraction: f,
                })
            });
            ev(WorkerEvent::Exported(r.map_err(|e| format!("{e:#}"))));
        }
    }
}

/// `audio` as one channel: takes are mono, and so is a take made from a stereo source.
fn mono(audio: Arc<Audio>) -> Arc<Audio> {
    if audio.channels == 1 {
        audio
    } else {
        Arc::new(Audio::mono(audio.to_mono()))
    }
}

/// The backing's contour from the cache when it was made from this file by this analyser, else
/// analysed and cached.
fn analyse_backing(
    audio: &Audio,
    source: &Path,
    cache: &Path,
    rate: u32,
    ev: &dyn Fn(WorkerEvent),
) -> Result<Contour> {
    let hash = hash_file(source)?;
    if let Ok(c) = Contour::load(cache)
        && c.analyzer_version == ANALYZER_VERSION
        && c.source_hash == hash
    {
        return Ok(c);
    }
    let mut c = analyse(&audio.to_mono(), rate, 0, |f| {
        ev(WorkerEvent::Progress {
            label: "Analysing backing track".into(),
            fraction: f,
        })
    });
    c.source_hash = hash;
    c.save(cache)
        .with_context(|| format!("could not cache it in {}", cache.display()))?;
    Ok(c)
}

/// `audio` (a take whose pYIN contour is `contour`) shifted so each note moves `steps` scale
/// degrees within `key`.
fn harmonise(
    audio: &Audio,
    contour: &Contour,
    key: Scale,
    steps: i32,
    rate: u32,
    progress: impl Fn(f32),
) -> Result<Audio> {
    let notes = crate::feedback::notes(contour, rate);
    anyhow::ensure!(!notes.is_empty(), "no sung notes were found in it");
    let curve = shift_curve(&notes, key, steps);
    let start = contour.start_frame;
    stretch::transpose(
        audio,
        rate,
        |k| shift_at(&curve, start + k as i64) as f32,
        |f| {
            progress(f);
            true
        },
    )
    .context("cancelled")
}

/// A tuned take rendered in full from its original (`orig`, whose contour is `contour`).
fn render_tuning(
    orig: &Audio,
    contour: &Contour,
    tuning: &Tuning,
    start_frame: i64,
    rate: u32,
    progress: impl Fn(f32),
) -> Result<Audio> {
    let curve = ShiftCurve::new(contour, tuning.curve(contour, rate));
    stretch::transpose(
        orig,
        rate,
        |k| curve.at(start_frame + k as i64),
        |f| {
            progress(f);
            true
        },
    )
    .context("cancelled")
}

/// `render` with song frames `[a, b)` re-rendered from `orig` with `curve` (see
/// [`stretch::transpose_region`]). Errs when `ticket` goes stale meanwhile.
fn retune(
    orig: &Audio,
    render: &Audio,
    curve: &ShiftCurve,
    (a, b): (i64, i64),
    start_frame: i64,
    rate: u32,
    ticket: &StretchTicket,
) -> Result<Audio> {
    let rel = |f: i64| (f - start_frame).max(0) as usize;
    stretch::transpose_region(
        orig,
        render,
        rate,
        (rel(a), rel(b)),
        |k| curve.at(start_frame + k as i64),
        |_| ticket.is_current(),
    )
    .context("superseded by a newer edit")
}

/// Writes a WAV through a temporary file, so a crash never leaves a half-written take.
fn write_wav_atomic(path: &Path, audio: &Audio, rate: u32) -> Result<()> {
    let tmp = path.with_extension("wav.tmp");
    write_wav(&tmp, audio, rate)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// A tuned take's notes and original contour from its sidecars, and its render: re-rendered in
/// full from `.orig.wav` when it is missing, unreadable or older than `.tune.json` (an edit whose
/// region render never reached the disk).
fn open_tuned(project: &Project, entry: &TakeEntry) -> Result<(Tuning, Contour, Arc<Audio>)> {
    let id = entry.id;
    let tune_path = project.take_file(id, "tune.json");
    let tuning = takes::load_tuning(&tune_path).context("its notes (tune.json)")?;
    let contour =
        Contour::load(&project.take_file(id, "orig.f0")).context("its original contour")?;
    let wav = project.take_wav(id);
    let modified = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let stale = match (modified(&wav), modified(&tune_path)) {
        (Some(w), Some(t)) => w < t,
        _ => true,
    };
    if !stale && let Ok((a, _)) = read_wav(&wav) {
        return Ok((tuning, contour, Arc::new(a)));
    }
    let rate = project.manifest.sample_rate;
    let (orig, _) = read_wav(&project.take_file(id, "orig.wav")).context("its original audio")?;
    let out = render_tuning(&orig, &contour, &tuning, entry.start_frame, rate, |_| {})?;
    write_wav_atomic(&wav, &out, rate)?;
    Ok((tuning, contour, Arc::new(out)))
}

/// Cache key of a stretched source: source content, stretcher and speed.
fn stretch_key(source: &Path, speed: Ratio) -> Result<String> {
    let hash: String = hash_file(source)?
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    Ok(format!(
        "{hash} {STRETCHER_VERSION} {}/{}\n",
        speed.p, speed.q
    ))
}

/// The source rendered for `speed`, from the cache when its key matches, else rendered and
/// cached (the key is written last, so an interrupted write is never reused). `None` if cancelled.
fn stretched(
    audio: &Audio,
    source: &Path,
    cache: &Path,
    rate: u32,
    speed: Ratio,
    ticket: &StretchTicket,
    progress: &dyn Fn(f32),
) -> Result<Option<Arc<Audio>>> {
    let key = stretch_key(source, speed)?;
    let key_path = cache.with_extension("key");
    if std::fs::read_to_string(&key_path).is_ok_and(|k| k == key)
        && let Ok((a, r)) = read_wav(cache)
        && r == rate
    {
        progress(1.0);
        return Ok(Some(Arc::new(a)));
    }
    let _ = std::fs::remove_file(&key_path);
    let Some(out) = stretch::render(audio, rate, speed, |f| {
        progress(f);
        ticket.is_current()
    }) else {
        return Ok(None);
    };
    if let Some(dir) = cache.parent() {
        std::fs::create_dir_all(dir)?;
    }
    write_wav(cache, &out, rate)?;
    std::fs::write(&key_path, key)?;
    Ok(Some(Arc::new(out)))
}

pub fn hash_file(path: &Path) -> Result<[u8; 32]> {
    let mut h = blake3::Hasher::new();
    h.update_reader(std::fs::File::open(path)?)?;
    Ok(*h.finalize().as_bytes())
}

fn import(
    kind: SourceKind,
    from: &Path,
    project_dir: &Path,
    rate: u32,
    ev: &dyn Fn(WorkerEvent),
) -> Result<(Arc<Audio>, Source, [u8; 32])> {
    ev(WorkerEvent::Progress {
        label: format!("Importing {}", kind.label()),
        fraction: 0.0,
    });
    let audio = load_for_project(from, rate)?;
    let dest = project_dir.join(kind.file());
    write_wav(&dest, &audio, rate)?;
    let hash = hash_file(&dest)?;
    let original_name = from
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    ev(WorkerEvent::Progress {
        label: format!("Importing {}", kind.label()),
        fraction: 1.0,
    });
    Ok((
        Arc::new(audio),
        Source {
            file: kind.file().into(),
            original_name,
        },
        hash,
    ))
}

fn open(dir: &Path, ev: &dyn Fn(WorkerEvent)) -> Result<LoadedProject> {
    let mut project = Project::open(dir)?;
    let recovered = project.recover_orphan_takes()?;
    let label = "Opening project".to_string();
    ev(WorkerEvent::Progress {
        label: label.clone(),
        fraction: 0.0,
    });

    let load = |s: &Option<Source>| -> Result<Option<Arc<Audio>>> {
        match s {
            Some(s) => {
                let (a, _) = read_wav(&project.path(&s.file))
                    .with_context(|| format!("missing {}", s.file))?;
                Ok(Some(Arc::new(a)))
            }
            None => Ok(None),
        }
    };
    let backing = load(&project.manifest.backing)?;
    let vocals = match load(&project.manifest.vocals)? {
        Some(a) => Some((
            a,
            hash_file(&project.path(project.manifest.vocals.as_ref().unwrap().file.as_str()))?,
        )),
        None => None,
    };
    let reference = vocals.as_ref().and_then(|(_, hash)| {
        Contour::load(&project.reference_cache())
            .ok()
            .filter(|c| c.analyzer_version == ANALYZER_VERSION && &c.source_hash == hash)
    });

    let mut loaded_takes = Vec::new();
    let n = project.manifest.takes.len().max(1);
    for (k, entry) in project.manifest.takes.iter().enumerate() {
        let tune = match entry.tuned.is_some().then(|| open_tuned(&project, entry)) {
            Some(Ok((tuning, contour, audio))) => Some((tuning, contour, audio)),
            Some(Err(e)) => {
                ev(WorkerEvent::Error(format!(
                    "Tuned take {} can be played but not edited: {e:#}",
                    entry.id
                )));
                None
            }
            None => None,
        };
        let wav = project.take_wav(entry.id);
        if let Some((tuning, contour, audio)) = tune {
            let predicted = crate::pitch::tune::predicted_contour(
                &contour,
                &tuning.curve(&contour, project.manifest.sample_rate),
            );
            loaded_takes.push(LoadedTake {
                entry: entry.clone(),
                audio,
                contour: Some(predicted),
                scores: takes::load_scores(&project.take_file(entry.id, "scores.json")),
                tune: Some((tuning, contour)),
            });
            ev(WorkerEvent::Progress {
                label: label.clone(),
                fraction: (k + 1) as f32 / n as f32,
            });
            continue;
        }
        let audio = match read_wav(&wav) {
            Ok((a, _)) => Arc::new(a),
            Err(e) => {
                ev(WorkerEvent::Error(format!(
                    "Take {} could not be read and was skipped: {e:#}",
                    entry.id
                )));
                continue;
            }
        };
        let contour = Contour::load(&project.take_file(entry.id, "f0"))
            .ok()
            .filter(|c| c.analyzer_version == ANALYZER_VERSION);
        let scores = takes::load_scores(&project.take_file(entry.id, "scores.json"));
        loaded_takes.push(LoadedTake {
            entry: entry.clone(),
            audio,
            contour,
            scores,
            tune: None,
        });
        ev(WorkerEvent::Progress {
            label: label.clone(),
            fraction: (k + 1) as f32 / n as f32,
        });
    }
    Ok(LoadedProject {
        project,
        backing,
        vocals,
        reference,
        takes: loaded_takes,
        recovered,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn harmonise_moves_each_note_within_the_key() {
        use crate::pitch::note::{hz_to_midi, midi_to_hz};
        let rate = 48_000u32;
        // A sung line C4 D4 E4, half a second each, with a little vibrato.
        let line = [60.0f32, 62.0, 64.0];
        let mut phase = 0.0f32;
        let mut samples = Vec::new();
        for &m in &line {
            for i in 0..rate as usize / 2 {
                let t = i as f32 / rate as f32;
                let hz = midi_to_hz(m + 0.2 * (std::f32::consts::TAU * 5.0 * t).sin());
                phase += std::f32::consts::TAU * hz / rate as f32;
                samples.push(0.4 * (phase.sin() + 0.5 * (2.0 * phase).sin()));
            }
        }
        let audio = Audio::mono(samples);
        let start = 4800;
        let contour = analyse(&audio.to_mono(), rate, start, |_| {});
        let key = Scale::new(0, crate::pitch::harmony::ScaleKind::Major);
        let out = harmonise(&audio, &contour, key, 2, rate, |_| {}).unwrap();
        assert_eq!(out.frames(), audio.frames());

        // A 3rd above in C major: C→E (+4), D→F (+3), E→G (+3).
        let shifted = analyse(&out.to_mono(), rate, start, |_| {});
        for (k, want) in [64.0f32, 65.0, 67.0].into_iter().enumerate() {
            let mid = start + (k as i64 * 2 + 1) * rate as i64 / 4;
            let got = (-2..=2)
                .filter_map(|d| shifted.hz_at(mid + d * rate as i64 / 20))
                .map(hz_to_midi)
                .sum::<f32>()
                / 5.0;
            assert!((got - want).abs() < 0.3, "note {k}: {got} vs {want}");
        }
    }

    /// A sung line at `start`: each `(midi, secs)` note with a ±0.15 st vibrato and a 0.1 s pause
    /// after it. Returns the audio and each note's sample span.
    fn sung_line(notes: &[(f32, f32)], rate: u32) -> (Audio, Vec<(usize, usize)>) {
        use crate::pitch::note::midi_to_hz;
        let (mut samples, mut spans, mut phase) = (Vec::new(), Vec::new(), 0.0f32);
        for &(m, secs) in notes {
            let start = samples.len();
            for i in 0..(secs * rate as f32) as usize {
                let t = i as f32 / rate as f32;
                let hz = midi_to_hz(m + 0.15 * (std::f32::consts::TAU * 5.5 * t).sin());
                phase += std::f32::consts::TAU * hz / rate as f32;
                samples.push(0.4 * (phase.sin() + 0.5 * (2.0 * phase).sin()));
            }
            spans.push((start, samples.len()));
            samples.extend(std::iter::repeat_n(0.0, rate as usize / 10));
        }
        (Audio::mono(samples), spans)
    }

    /// Runs a job and returns its events.
    fn run_job(job: Job) -> Vec<WorkerEvent> {
        let out = std::cell::RefCell::new(Vec::new());
        run(job, &|e| out.borrow_mut().push(e));
        out.into_inner()
    }

    fn temp_project(name: &str) -> Project {
        let dir =
            std::env::temp_dir().join(format!("tuned-record-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Project::create(&dir, 48_000).unwrap()
    }

    #[test]
    fn snapping_lands_each_note_on_the_scale() {
        use crate::pitch::harmony::ScaleKind;
        let rate = 48_000u32;
        // C4 +30 ¢, E4 −25 ¢, G4 +40 ¢, A4 −20 ¢ in C major.
        let (audio, spans) =
            sung_line(&[(60.3, 0.4), (63.75, 0.4), (67.4, 0.4), (68.8, 0.4)], rate);
        let start = 9_600i64;
        let contour = analyse(&audio.to_mono(), rate, start, |_| {});
        let p = temp_project("snap");
        let events = run_job(Job::Tune {
            id: 2,
            source: TakeSource::Take(1),
            audio: Arc::new(audio),
            contour,
            scale: Scale::new(0, ScaleKind::Major),
            rate,
            start_frame: start,
            project_dir: p.dir.clone(),
        });
        let Some(WorkerEvent::Tuned {
            entry,
            audio: out,
            orig,
            tuning,
            ..
        }) = events
            .into_iter()
            .find(|e| !matches!(e, WorkerEvent::Progress { .. }))
        else {
            panic!("no Tuned event");
        };
        assert_eq!(
            entry.tuned_label().as_deref(),
            Some("tuned take 1 · C major")
        );
        assert_eq!(tuning.notes.len(), 4);
        assert_eq!(out.frames(), orig.frames(), "same length as the source");
        for ext in ["wav", "orig.wav", "orig.f0", "tune.json", "start"] {
            assert!(p.take_file(2, ext).exists(), "{ext}");
        }

        // Measured again as the snap measured them (each note's core median), every note sits
        // within ±10 ¢ of its scale note.
        let again = analyse(&out.to_mono(), rate, start, |_| {});
        let want = [60.0f32, 64.0, 67.0, 69.0];
        for (k, ((&(a, b), n), want)) in spans.iter().zip(&tuning.notes).zip(want).enumerate() {
            assert_eq!(n.target, want, "note {k} target");
            let got = crate::feedback::note_pitch(&again, n.start, n.end).unwrap();
            assert!((got - want).abs() < 0.1, "note {k}: {got} vs {want}");
            // Onset: first loud sample, in the source and in the tuned take.
            let onset = |v: &[f32]| (a..b).find(|&i| v[i].abs() > 0.1).unwrap() as i64;
            let d = onset(&out.samples) - onset(&orig.samples);
            assert!(
                d.abs() <= rate as i64 / 100,
                "note {k} onset moved {d} frames"
            );
        }
        let _ = std::fs::remove_dir_all(&p.dir);
    }

    #[test]
    fn tuned_take_outlives_its_source_and_reopens_with_edits() {
        use crate::pitch::harmony::ScaleKind;
        let rate = 48_000u32;
        let mut p = temp_project("tuned-reopen");
        let (audio, _) = sung_line(&[(57.3, 0.4), (59.8, 0.4), (62.2, 0.4)], rate);
        // Take 1, as recorded.
        write_wav(&p.take_wav(1), &audio, rate).unwrap();
        p.manifest.takes.push(TakeEntry::new(1, 0));
        p.manifest.next_take_id = 3;
        p.save().unwrap();
        let contour = analyse(&audio.to_mono(), rate, 0, |_| {});
        let events = run_job(Job::Tune {
            id: 2,
            source: TakeSource::Take(1),
            audio: Arc::new(audio),
            contour,
            scale: Scale::new(9, ScaleKind::NaturalMinor),
            rate,
            start_frame: 0,
            project_dir: p.dir.clone(),
        });
        let Some(WorkerEvent::Tuned { entry, tuning, .. }) = events
            .into_iter()
            .find(|e| !matches!(e, WorkerEvent::Progress { .. }))
        else {
            panic!("no Tuned event");
        };
        p.manifest.takes.push(entry);
        p.save().unwrap();

        // The source goes; the tuned take is edited (as the app does: tune.json at once, the
        // render later) and the app closes before that render reaches the disk.
        p.delete_take(1).unwrap();
        let mut edited = tuning.clone();
        edited.set_target(1, 61.0);
        edited.rekey(Scale::new(0, ScaleKind::Major));
        takes::save_tuning(&p.take_file(2, "tune.json"), &edited).unwrap();
        let an_hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options()
            .write(true)
            .open(p.take_wav(2))
            .unwrap()
            .set_modified(an_hour_ago)
            .unwrap();

        let lp = open(&p.dir, &|_| {}).unwrap();
        assert_eq!(lp.takes.len(), 1);
        let t = &lp.takes[0];
        let (tuning, orig_contour) = t.tune.as_ref().expect("still editable");
        assert_eq!(tuning, &edited, "the edits and scale are back");
        assert_eq!(
            t.entry.tuned.as_ref().map(|f| f.source),
            Some(TakeSource::Take(1)),
            "label keeps the deleted source's number"
        );
        // Its audio is the edited tuning, rendered from its own copy of the original.
        let (orig, _) = read_wav(&p.take_file(2, "orig.wav")).unwrap();
        let want = render_tuning(&orig, orig_contour, &edited, 0, rate, |_| {}).unwrap();
        assert!(
            t.audio.samples == want.samples,
            "re-rendered from the edits"
        );
        // And written back, so the next open reads it as it is.
        let (on_disk, _) = read_wav(&p.take_wav(2)).unwrap();
        assert!(on_disk.samples == want.samples);
        let _ = std::fs::remove_dir_all(&p.dir);
    }

    /// The first event that is not progress.
    fn result(events: Vec<WorkerEvent>) -> WorkerEvent {
        events
            .into_iter()
            .find(|e| !matches!(e, WorkerEvent::Progress { .. }))
            .expect("a result")
    }

    #[test]
    fn takes_made_from_a_stereo_source_are_mono_and_start_at_zero() {
        use crate::pitch::harmony::ScaleKind;
        let rate = 48_000u32;
        let p = temp_project("from-source");
        let (line, _) = sung_line(&[(60.3, 0.4), (64.2, 0.4), (67.1, 0.4)], rate);
        // A stereo stem with a lead-in: the voice starts 0.3 s into the song.
        let lead = vec![0.0; rate as usize * 3 / 10];
        let stereo = Arc::new(Audio {
            channels: 2,
            samples: lead
                .iter()
                .chain(&line.samples)
                .flat_map(|&v| [v, v * 0.8])
                .collect(),
        });
        let contour = analyse(&stereo.to_mono(), rate, 0, |_| {});
        let source = TakeSource::Track(SourceKind::Vocals);
        let key = Scale::new(0, ScaleKind::Major);

        let ev = result(run_job(Job::Tune {
            id: 2,
            source,
            audio: stereo.clone(),
            contour: contour.clone(),
            scale: key,
            rate,
            start_frame: 0,
            project_dir: p.dir.clone(),
        }));
        let WorkerEvent::Tuned {
            entry, audio, orig, ..
        } = ev
        else {
            panic!("no Tuned event");
        };
        assert_eq!((audio.channels, orig.channels), (1, 1));
        assert_eq!(audio.frames(), stereo.frames(), "as long as the source");
        assert_eq!(entry.start_frame, 0);
        assert_eq!(
            entry.tuned_label().as_deref(),
            Some("tuned guide voice · C major")
        );
        let (orig_wav, _) = read_wav(&p.take_file(2, "orig.wav")).unwrap();
        assert_eq!(orig_wav.channels, 1, "its own mono copy");

        let ev = result(run_job(Job::Harmonise {
            id: 3,
            source,
            audio: stereo.clone(),
            contour,
            key,
            steps: 2,
            rate,
            start_frame: 0,
            project_dir: p.dir.clone(),
        }));
        let WorkerEvent::Harmonised { entry, audio, .. } = ev else {
            panic!("no Harmonised event");
        };
        assert_eq!(audio.channels, 1);
        assert_eq!(audio.frames(), stereo.frames());
        assert_eq!(entry.start_frame, 0);
        assert_eq!(
            entry.harmony_label().as_deref(),
            Some("3rd above guide voice · C major")
        );
        let (wav, _) = read_wav(&p.take_wav(3)).unwrap();
        assert_eq!((wav.channels, wav.frames()), (1, stereo.frames()));
        let _ = std::fs::remove_dir_all(&p.dir);
    }

    #[test]
    fn backing_analysis_is_cached_by_the_file() {
        let rate = 48_000u32;
        let p = temp_project("backing-f0");
        let (line, _) = sung_line(&[(57.0, 0.4)], rate);
        let src = p.path(SourceKind::Backing.file());
        write_wav(&src, &line, rate).unwrap();
        let job = || Job::AnalyseBacking {
            audio: Arc::new(Audio::mono(line.samples.clone())),
            source: src.clone(),
            cache: p.backing_cache(),
            rate,
        };
        let first = run_job(job());
        assert!(
            first
                .iter()
                .any(|e| matches!(e, WorkerEvent::Progress { .. }))
        );
        let Some(WorkerEvent::BackingAnalysed { result: Ok(c), .. }) = first.into_iter().last()
        else {
            panic!("no contour");
        };
        assert!(p.backing_cache().exists());
        let again = run_job(job());
        assert_eq!(again.len(), 1, "read from the cache, no analysis");
        let WorkerEvent::BackingAnalysed { result: Ok(c2), .. } = &again[0] else {
            panic!("no contour");
        };
        assert_eq!(c2.hz, c.hz);
        let _ = std::fs::remove_dir_all(&p.dir);
    }

    #[test]
    fn a_stale_retune_neither_writes_nor_returns_audio() {
        let rate = 48_000u32;
        let p = temp_project("stale");
        let (audio, _) = sung_line(&[(60.0, 0.4)], rate);
        let audio = Arc::new(audio);
        let mut c = Contour::new(0, 256);
        c.push(Some(261.6), 0.9);
        let current = Arc::new(AtomicU64::new(2));
        let job = |generation| Job::Retune {
            id: 2,
            ticket: StretchTicket {
                generation,
                current: current.clone(),
            },
            region: (0, audio.frames() as i64),
            curve: ShiftCurve::new(&c, vec![0.5]),
            orig: audio.clone(),
            render: audio.clone(),
            start_frame: 0,
            rate,
            wav: p.take_wav(2),
        };
        let ev = run_job(job(1));
        assert!(matches!(
            &ev[..],
            [WorkerEvent::Retuned { result: Err(_), .. }]
        ));
        assert!(!p.take_wav(2).exists(), "a stale render is not written");
        let ev = run_job(job(2));
        assert!(matches!(
            &ev[..],
            [WorkerEvent::Retuned { result: Ok(_), .. }]
        ));
        assert!(p.take_wav(2).exists());
        let _ = std::fs::remove_dir_all(&p.dir);
    }

    #[test]
    fn stretch_cache_is_reused_until_the_source_changes() {
        let dir =
            std::env::temp_dir().join(format!("tuned-record-test-stretch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let rate = 48_000;
        let audio = Audio::mono(
            (0..rate as usize)
                .map(|i| (i as f32 * 0.03).sin() * 0.3)
                .collect(),
        );
        let source = dir.join("vocals.wav");
        write_wav(&source, &audio, rate).unwrap();
        let cache = dir.join("cache/stretch-vocals-60.wav");
        let ticket = StretchTicket {
            generation: 1,
            current: Arc::new(AtomicU64::new(1)),
        };
        let speed = Ratio::new(3, 5);
        let calls = Cell::new(0);
        let count = |_: f32| calls.set(calls.get() + 1);

        let first = stretched(&audio, &source, &cache, rate, speed, &ticket, &count)
            .unwrap()
            .unwrap();
        assert!(calls.get() > 1, "rendered");
        assert_eq!(first.frames(), rate as usize * 5 / 3);

        calls.set(0);
        let again = stretched(&audio, &source, &cache, rate, speed, &ticket, &count)
            .unwrap()
            .unwrap();
        assert_eq!(calls.get(), 1, "loaded from the cache");
        assert_eq!(again.samples, first.samples);

        // Another source file: the key no longer matches.
        let other = Audio::mono(vec![0.2; rate as usize]);
        write_wav(&source, &other, rate).unwrap();
        calls.set(0);
        stretched(&other, &source, &cache, rate, speed, &ticket, &count)
            .unwrap()
            .unwrap();
        assert!(calls.get() > 1, "re-rendered");

        // A newer request cancels.
        ticket.current.store(2, Relaxed);
        let _ = std::fs::remove_file(cache.with_extension("key"));
        assert!(
            stretched(&other, &source, &cache, rate, speed, &ticket, &count)
                .unwrap()
                .is_none()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
