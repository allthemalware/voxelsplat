//! Rendering a model on a worker thread, with no engine types involved.
//!
//! The Godot classes in `lib.rs` wrap these types; everything here is plain Rust so it can
//! be tested without an engine.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use voxelsplat_model::{ClipSettings, ClipSheets, Model, ModelSettings, render_model};

/// Splits `settings` into one settings value per clip, so progress and cancellation work
/// between clips. A model without animation gives a single entry that renders its still.
pub fn clip_plan(model: &Model, settings: &ModelSettings) -> Vec<ModelSettings> {
    let names: Vec<String> = if settings.clips.is_empty() {
        model.clip_names().iter().map(|n| (*n).to_owned()).collect()
    } else {
        settings.clips.iter().map(|c| c.name.clone()).collect()
    };
    if names.is_empty() {
        return vec![settings.clone()];
    }
    names
        .into_iter()
        .map(|name| {
            let mut one = settings.clone();
            let options = settings
                .clips
                .iter()
                .find(|c| c.name == name)
                .cloned()
                .unwrap_or_else(|| ClipSettings {
                    name,
                    ..ClipSettings::default()
                });
            one.clips = vec![options];
            one
        })
        .collect()
}

/// Parses the settings text the game passes in.
pub fn parse_settings(text: &str) -> Result<ModelSettings, String> {
    let text = if text.trim().is_empty() { "{}" } else { text };
    ModelSettings::from_json(text).map_err(|e| e.to_string())
}

/// Renders every clip in turn; stops early (with an error) once `cancel` is set.
fn run_plan(
    model: &Model,
    plan: &[ModelSettings],
    threads: usize,
    done: &AtomicUsize,
    cancel: &AtomicBool,
) -> Result<Vec<ClipSheets>, String> {
    let mut out = Vec::new();
    for one in plan {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelled".to_owned());
        }
        out.extend(render_model(model, one, threads).map_err(|e| e.to_string())?);
        done.fetch_add(1, Ordering::Relaxed);
    }
    Ok(out)
}

/// Renders everything on the calling thread.
pub fn render_blocking(
    model: &Model,
    settings: &ModelSettings,
    threads: usize,
) -> Result<Vec<ClipSheets>, String> {
    let plan = clip_plan(model, settings);
    run_plan(
        model,
        &plan,
        threads,
        &AtomicUsize::new(0),
        &AtomicBool::new(false),
    )
}

type Outcome = Result<Vec<ClipSheets>, String>;

/// A render running on its own thread.
pub struct Worker {
    total: usize,
    done: Arc<AtomicUsize>,
    cancel: Arc<AtomicBool>,
    outcome: Arc<Mutex<Option<Outcome>>>,
    finished: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl Worker {
    pub fn start(model: Arc<Model>, settings: &ModelSettings, threads: usize) -> Worker {
        let plan = clip_plan(&model, settings);
        let total = plan.len();
        let done = Arc::new(AtomicUsize::new(0));
        let cancel = Arc::new(AtomicBool::new(false));
        let outcome = Arc::new(Mutex::new(None));
        let finished = Arc::new(AtomicBool::new(false));
        let handle = {
            let (done, cancel, outcome, finished) = (
                done.clone(),
                cancel.clone(),
                outcome.clone(),
                finished.clone(),
            );
            std::thread::spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    run_plan(&model, &plan, threads, &done, &cancel)
                }))
                .unwrap_or_else(|_| Err("the renderer stopped unexpectedly".to_owned()));
                *outcome.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
                finished.store(true, Ordering::Release);
            })
        };
        Worker {
            total,
            done,
            cancel,
            outcome,
            finished,
            handle: Some(handle),
        }
    }

    pub fn is_done(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }

    /// Clips rendered over clips planned, 0 to 1.
    pub fn progress(&self) -> f64 {
        if self.is_done() {
            return 1.0;
        }
        self.done.load(Ordering::Relaxed) as f64 / self.total.max(1) as f64
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// The finished result; `None` before the worker is done or once taken.
    pub fn take(&mut self) -> Option<Outcome> {
        if !self.is_done() {
            return None;
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        self.outcome
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rigid() -> Arc<Model> {
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../fixtures/models/rigid_trap.glb"
        ))
        .unwrap();
        Arc::new(Model::from_glb(&bytes).unwrap().with_name("rigid_trap"))
    }

    #[test]
    fn empty_settings_text_is_defaults() {
        assert_eq!(parse_settings("  ").unwrap(), ModelSettings::default());
        assert!(parse_settings("{").is_err());
        assert!(parse_settings(r#"{"views":[]}"#).is_err());
    }

    #[test]
    fn plan_has_one_entry_per_clip() {
        let model = rigid();
        let names: Vec<String> = model.clip_names().iter().map(|n| (*n).to_owned()).collect();
        let plan = clip_plan(&model, &ModelSettings::default());
        assert_eq!(plan.len(), names.len().max(1));
        for (one, name) in plan.iter().zip(&names) {
            assert_eq!(one.clips.len(), 1);
            assert_eq!(&one.clips[0].name, name);
        }
    }

    #[test]
    fn plan_keeps_clip_options() {
        let model = rigid();
        let Some(name) = model.clip_names().first().map(|n| (*n).to_owned()) else {
            return;
        };
        let text = format!(r#"{{"clips":[{{"name":"{name}","fps":6}}]}}"#);
        let plan = clip_plan(&model, &parse_settings(&text).unwrap());
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].clips[0].fps, 6);
    }

    fn small() -> ModelSettings {
        parse_settings(r#"{"voxels_per_tile":8,"views":[0,1],"passes":["normal","depth"]}"#)
            .unwrap()
    }

    #[test]
    fn worker_matches_blocking_render() {
        let model = rigid();
        let settings = small();
        let direct = render_blocking(&model, &settings, 1).unwrap();
        let mut worker = Worker::start(model, &settings, 1);
        while !worker.is_done() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(worker.progress(), 1.0);
        let result = worker.take().unwrap().unwrap();
        assert!(worker.take().is_none());
        assert_eq!(direct.len(), result.len());
        for (a, b) in direct.iter().zip(&result) {
            assert_eq!(a.base, b.base);
            assert_eq!(a.sidecar, b.sidecar);
            assert_eq!(
                a.images.keys().collect::<Vec<_>>(),
                b.images.keys().collect::<Vec<_>>()
            );
            for (pass, image) in &a.images {
                assert_eq!(image.rgba, b.images[pass].rgba, "{pass}");
            }
        }
    }

    #[test]
    fn cancel_stops_the_worker() {
        let model = rigid();
        let mut worker = Worker::start(model, &small(), 1);
        worker.cancel();
        while !worker.is_done() {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // Either it was cancelled before the first clip or it had already finished.
        let _ = worker.take().unwrap();
    }

    #[test]
    fn unknown_clip_is_an_error() {
        let model = rigid();
        let settings = parse_settings(r#"{"clips":[{"name":"nope"}]}"#).unwrap();
        assert!(render_blocking(&model, &settings, 1).is_err());
    }
}
