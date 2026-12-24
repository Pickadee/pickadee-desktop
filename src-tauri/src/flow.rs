//! The flow bar (spec §4, hand-off spec 2026-11-18): Import → Analyse → Cull → Rejects. Each step
//! is done, current, waiting or running in the background (Analyse), with a live count. Done steps can be opened; going back undoes
//! nothing. Cull opens as soon as Import is done.

use pickadee_library::{EventCounts, Step};
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StepStatus {
    Done,
    Current,
    Waiting,
    /// A background step in progress (Analyse): never takes the current slot.
    Running,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepState {
    /// "import", "analyse", "cull", "rejects".
    pub step: String,
    pub name: String,
    pub status: StepStatus,
    pub count: String,
    /// Whether clicking the step opens it.
    pub open: bool,
    /// How full the step's bar is, 0 to 1.
    pub progress: f64,
}

fn name(step: Step) -> &'static str {
    match step {
        Step::Import => "Import",
        Step::Analyse => "Analyse",
        Step::Cull => "Cull",
        Step::Rejects => "Rejects",
    }
}

/// Where an event's photos came from (plan nas-events): Pickadee's import, or found on the NAS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Origin {
    /// Found on the NAS: its Import step is done, "In the library · N photos".
    pub found: bool,
    /// Its photos have been read once (always, for Pickadee's own).
    pub read: bool,
    /// The engine analyses it (a found event once opened).
    pub analyse: bool,
}

#[cfg(test)]
impl Origin {
    /// An event of Pickadee's own (imported).
    pub const PICKADEE: Origin = Origin { found: false, read: true, analyse: true };
}

/// The event's steps; `analysed` is how many of its photos have an engine result.
/// (The app reads `flow_of`; the tests read both.)
#[cfg(test)]
pub fn flow(c: &EventCounts, analysed: usize, done: &[Step]) -> Vec<StepState> {
    flow_of(c, analysed, done, Origin::PICKADEE)
}

/// `flow` for an event of either origin. A found event's Import step is done (its photos are on
/// the NAS already), and its analysis waits until it is opened.
pub fn flow_of(c: &EventCounts, analysed: usize, done: &[Step], origin: Origin) -> Vec<StepState> {
    let mut done = done.to_vec();
    if origin.found && !done.contains(&Step::Import) {
        done.push(Step::Import);
    }
    let done = done.as_slice();
    let is_done = |s: Step| match s {
        Step::Rejects => done.contains(&Step::Rejects) || (done.contains(&Step::Cull) && c.rejects_marked == 0),
        Step::Analyse => c.photos > 0 && analysed >= c.photos && done.contains(&Step::Import),
        _ => done.contains(&s),
    };
    let mut current_taken = false;
    Step::ALL
        .iter()
        .map(|&step| {
            let status = if is_done(step) {
                StepStatus::Done
            } else if step == Step::Analyse {
                if c.photos > 0 && origin.analyse { StepStatus::Running } else { StepStatus::Waiting }
            } else if !current_taken {
                current_taken = true;
                StepStatus::Current
            } else {
                StepStatus::Waiting
            };
            let open = (matches!(status, StepStatus::Done | StepStatus::Current) && step != Step::Analyse)
                || (step == Step::Cull && is_done(Step::Import));
            StepState {
                step: step.as_str().to_string(),
                name: name(step).to_string(),
                status,
                count: count(step, status, c, analysed, origin),
                open,
                progress: progress(step, status, c, analysed),
            }
        })
        .collect()
}

fn count(step: Step, status: StepStatus, c: &EventCounts, analysed: usize, origin: Origin) -> String {
    let photos = |n: usize| if n == 1 { "1 photo".to_string() } else { format!("{n} photos") };
    match step {
        Step::Import if origin.found && !origin.read => "In the library · not read yet".into(),
        Step::Import if origin.found => format!("In the library · {}", photos(c.photos)),
        Step::Analyse if status != StepStatus::Done && c.photos > 0 && !origin.analyse => "When you open it".into(),
        Step::Import if c.photos == 0 => "Waiting for the card".into(),
        Step::Import if status == StepStatus::Done => format!("{} copied, verified", c.photos),
        Step::Import => format!("{} copied so far", c.photos),
        Step::Analyse if status == StepStatus::Done => format!("{} analysed", c.photos),
        Step::Analyse if c.photos > 0 => format!("{analysed} of {} analysed", c.photos),
        Step::Analyse => "Waiting".into(),
        Step::Cull => format!("{} of {} decided", c.decided, c.photos),
        Step::Rejects if c.rejects_marked > 0 && status == StepStatus::Current => {
            format!("{} to confirm", c.rejects_marked)
        }
        Step::Rejects if c.rejects_marked > 0 => format!("{} marked so far", c.rejects_marked),
        Step::Rejects if c.rejects_moved > 0 => format!("{} in _Rejects", c.rejects_moved),
        Step::Rejects if status == StepStatus::Done => "No rejects".into(),
        Step::Rejects => "Waiting".into(),
    }
}

fn progress(step: Step, status: StepStatus, c: &EventCounts, analysed: usize) -> f64 {
    match status {
        StepStatus::Done => 1.0,
        StepStatus::Current => match step {
            Step::Cull if c.photos > 0 => c.decided as f64 / c.photos as f64,
            Step::Rejects if c.rejects_marked + c.rejects_moved > 0 => {
                c.rejects_moved as f64 / (c.rejects_marked + c.rejects_moved) as f64
            }
            Step::Import => 0.5,
            _ => 0.0,
        },
        StepStatus::Running if c.photos > 0 => analysed as f64 / c.photos as f64,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn statuses(f: &[StepState]) -> Vec<StepStatus> {
        f.iter().map(|s| s.status).collect()
    }

    const NEW: EventCounts =
        EventCounts { photos: 87, decided: 38, keepers: 30, five_star: 4, rejects_marked: 8, rejects_moved: 0 };

    #[test]
    fn a_fresh_import_is_at_cull_while_analysis_runs() {
        let f = flow(&NEW, 20, &[Step::Import]);
        use StepStatus::*;
        assert_eq!(statuses(&f), vec![Done, Running, Current, Waiting]);
        assert_eq!(f[0].count, "87 copied, verified");
        assert_eq!(f[1].count, "20 of 87 analysed");
        assert!((f[1].progress - 20.0 / 87.0).abs() < 1e-9);
        assert_eq!(f[2].count, "38 of 87 decided");
        assert_eq!(f[3].count, "8 marked so far");
        assert!((f[2].progress - 38.0 / 87.0).abs() < 1e-9);
        assert!(f[0].open && f[2].open && !f[3].open);
        assert!(!f[1].open, "Analyse has no screen yet (plan 2e)");
    }

    #[test]
    fn analysis_is_done_when_every_photo_has_a_result() {
        let f = flow(&NEW, 87, &[Step::Import]);
        assert_eq!((f[1].status, f[1].count.as_str(), f[1].progress), (StepStatus::Done, "87 analysed", 1.0));
        assert_eq!(f[2].status, StepStatus::Current);
        assert!(!f[1].open);
    }

    #[test]
    fn importing_is_the_current_step_and_cull_waits() {
        let f = flow(&EventCounts { photos: 40, ..EventCounts::default() }, 0, &[]);
        assert_eq!(f[0].status, StepStatus::Current);
        assert_eq!(f[0].count, "40 copied so far");
        assert_eq!((f[1].status, f[1].count.as_str()), (StepStatus::Running, "0 of 40 analysed"));
        assert!(!f[2].open);
        let empty = flow(&EventCounts::default(), 0, &[]);
        assert_eq!((empty[1].status, empty[1].count.as_str()), (StepStatus::Waiting, "Waiting"));
    }

    #[test]
    fn rejects_follow_cull() {
        let f = flow(&NEW, 87, &[Step::Import, Step::Cull]);
        assert_eq!(f[3].status, StepStatus::Current);
        assert_eq!(f[3].count, "8 to confirm");
        let moved = EventCounts { rejects_marked: 0, rejects_moved: 8, ..NEW };
        let f = flow(&moved, 87, &[Step::Import, Step::Cull, Step::Rejects]);
        assert_eq!(f[3].status, StepStatus::Done);
        assert_eq!(f[3].count, "8 in _Rejects");
        let none = EventCounts { rejects_marked: 0, ..NEW };
        let f = flow(&none, 87, &[Step::Import, Step::Cull]);
        assert_eq!((f[3].status, f[3].count.as_str()), (StepStatus::Done, "No rejects"));
        assert!(f.iter().all(|s| s.status != StepStatus::Current), "stage 1 ends here");
    }

    #[test]
    fn an_event_without_photos_waits_for_its_card() {
        let f = flow(&EventCounts::default(), 0, &[]);
        use StepStatus::*;
        assert_eq!(statuses(&f), vec![Current, Waiting, Waiting, Waiting]);
        assert_eq!(f[0].count, "Waiting for the card");
        assert!(f[1..].iter().all(|s| !s.open), "nothing to open before the card");
    }

    #[test]
    fn a_found_events_photos_are_on_the_nas_and_wait_to_be_analysed() {
        use StepStatus::*;
        let found = Origin { found: true, read: true, analyse: false };
        let c = EventCounts { photos: 198, ..EventCounts::default() };
        let f = flow_of(&c, 0, &[], found);
        assert_eq!(statuses(&f), vec![Done, Waiting, Current, Waiting]);
        assert_eq!((f[0].count.as_str(), f[0].progress), ("In the library · 198 photos", 1.0));
        assert_eq!((f[1].count.as_str(), f[1].progress), ("When you open it", 0.0));
        assert!(f[2].open, "Cull opens");
        assert_eq!(f[2].count, "0 of 198 decided");

        // Opened: analysed as usual.
        let opened = flow_of(&c, 40, &[], Origin { analyse: true, ..found });
        assert_eq!((opened[1].status, opened[1].count.as_str()), (Running, "40 of 198 analysed"));
        let all = flow_of(&c, 198, &[], Origin { analyse: true, ..found });
        assert_eq!(all[1].status, Done);

        // Before its first read, and an empty folder.
        let unread = flow_of(&EventCounts::default(), 0, &[], Origin { read: false, ..found });
        assert_eq!((unread[0].status, unread[0].count.as_str()), (Done, "In the library · not read yet"));
        let one = flow_of(&EventCounts { photos: 1, ..EventCounts::default() }, 0, &[], found);
        assert_eq!(one[0].count, "In the library · 1 photo");
        // Pickadee's own events are as before.
        assert_eq!(flow_of(&NEW, 20, &[Step::Import], Origin::PICKADEE), flow(&NEW, 20, &[Step::Import]));
    }

    #[test]
    fn the_flow_ends_at_rejects() {
        let f = flow(&NEW, 87, &[Step::Import]);
        assert_eq!(
            f.iter().map(|s| s.step.as_str()).collect::<Vec<_>>(),
            ["import", "analyse", "cull", "rejects"],
            "DxO and Lightroom are sidebar sections now (spec 2026-11-18 §2.4)"
        );
    }
}
