//! How much longer a run will take. It plays the rest of the queue forward, using the time each
//! app took before, or a guess from its size and type when it has never been timed.

use crate::{
    book::App,
    installer::Kind,
    queue::{Item, Job, Run, State},
};
use std::time::Duration;

/// Bytes a second, until this run has shown how fast the drive really is.
const DRIVE: f32 = 25e6;

/// How long an app or command usually takes, in seconds.
pub fn usual(job: &Job, limit: usize) -> f32 {
    match job {
        Job::Command(c) if c.usual > 0 => c.usual as f32,
        Job::Command(_) => 3.0,
        Job::App(a) if a.usual > 0 => a.usual as f32,
        Job::App(a) => guess(a) * if limit == 1 { 1.8 } else if limit == 2 { 1.3 } else { 1.0 },
    }
}

/// Seconds for an app that was never timed. `limit` stands for how strong the PC is.
fn guess(app: &App) -> f32 {
    let (start, per_mb) = match app.kind {
        Kind::Inno | Kind::Nsis | Kind::Squirrel => (6.0, 0.12),
        Kind::Msi => (12.0, 0.15),
        Kind::Burn | Kind::InstallShield => (18.0, 0.3),
        Kind::Msix | Kind::Script => (8.0, 0.1),
        Kind::Unknown => (14.0, 0.15),
    };
    start + app.size() as f32 / 1e6 * per_mb
}

/// Seconds until everything is over.
pub fn left(run: &Run, limit: usize) -> f32 {
    // Finished ones tell whether this PC is quicker or slower than the times on record.
    let (mut real, mut thought) = (20.0, 20.0);
    for item in &run.items {
        if let State::Done { took, .. } = item.state {
            real += took.as_secs_f32();
            thought += usual(&item.job, limit);
        }
    }
    let pace = (real / thought).clamp(0.4, 4.0);
    let speed = if run.copy_speed > 0.0 { run.copy_speed } else { DRIVE };

    let mut places = vec![0f32; limit.max(1)];
    let (mut one_at_a_time, mut copied, mut end) = (0f32, 0f32, 0f32);
    let mut queue: Vec<(&Item, f32)> = Vec::new();
    let mut commands = 0.0;
    for item in &run.items {
        let expected = usual(&item.job, limit) * pace;
        let running = match item.state {
            // One that takes longer than usual still has some way to go.
            State::Running(since) => (expected - since.elapsed().as_secs_f32()).max(expected * 0.15).max(2.0),
            State::Waiting => expected,
            _ if item.state.over() => continue,
            _ => 0.0,
        };
        match &item.job {
            Job::Command(_) => commands += if running > 0.0 { running } else { expected },
            Job::App(app) if running > 0.0 => {
                let place = places.iter_mut().min_by(|a, b| a.total_cmp(b)).unwrap();
                *place += running;
                end = end.max(*place);
                if !app.shares() {
                    one_at_a_time = one_at_a_time.max(*place);
                }
            }
            Job::App(app) => {
                if !item.ready {
                    let part = if let State::Copying(p) = item.state { 1.0 - p } else { 1.0 };
                    copied += app.size() as f32 * part / speed;
                }
                queue.push((item, if item.ready { 0.0 } else { copied }));
            }
        }
    }
    for (item, ready) in queue {
        let Job::App(app) = &item.job else { continue };
        let place = places.iter_mut().min_by(|a, b| a.total_cmp(b)).unwrap();
        let mut from = ready.max(*place);
        if !app.shares() {
            from = from.max(one_at_a_time);
        }
        *place = from + usual(&item.job, limit) * pace;
        end = end.max(*place);
        if !app.shares() {
            one_at_a_time = *place;
        }
    }
    end + commands
}

/// `about 3 min left`. Rounded, since it's only ever an estimate.
pub fn left_text(seconds: f32) -> String {
    match seconds {
        s if s < 8.0 => "a few seconds left".into(),
        s if s < 55.0 => format!("about {:.0} s left", (s / 10.0).ceil() * 10.0),
        s if s < 3600.0 => format!("about {:.0} min left", (s / 60.0).round().max(1.0)),
        s => format!("about {:.1} hours left", s / 3600.0),
    }
}

/// The new usual time after another install, leaning towards what was known before.
pub fn learn(usual: u32, took: Duration) -> u32 {
    let took = took.as_secs_f32().round().max(1.0) as u32;
    if usual == 0 { took } else { (usual * 2 + took).div_ceil(3) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Record;
    use std::time::Instant;

    fn item(kind: Kind, usual: u32, state: State) -> Item {
        let files = vec![Record { path: "a".into(), size: 25_000_000, sha256: String::new() }];
        let app = App { id: "a".into(), name: "A".into(), file: "a".into(), kind, args: "/S".into(), silent: true, from_drive: false, presets: vec![], listed_as: String::new(), usual, files };
        Item { state, ..Item::new(Job::App(app)) }
    }

    #[test]
    fn plays_the_queue_forward() {
        let run = |items: Vec<Item>| Run { items, ..Run::default() };
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1.0, "{a} instead of {b}");
        // One second to copy each, ten to install.
        let two = || vec![item(Kind::Nsis, 10, State::Queued), item(Kind::Nsis, 10, State::Queued)];
        near(left(&run(two()), 1), 21.0);
        near(left(&run(two()), 2), 12.0);
        // MSI packages can't share.
        near(left(&run(vec![item(Kind::Msi, 10, State::Queued), item(Kind::Msi, 10, State::Queued)]), 4), 21.0);
        // Halfway through one, and never below zero for one that's late.
        let since = |s: u64| State::Running(Instant::now() - Duration::from_secs(s));
        near(left(&run(vec![item(Kind::Nsis, 10, since(5))]), 1), 5.0);
        assert!(left(&run(vec![item(Kind::Nsis, 10, since(500))]), 1) >= 1.5);
        assert_eq!(left(&run(vec![item(Kind::Nsis, 10, State::Failed)]), 1), 0.0);
        // A PC that turns out to be slow makes the rest take longer.
        let slow = State::Done { took: Duration::from_secs(60), sure: true, restart: false };
        assert!(left(&run(vec![item(Kind::Nsis, 10, slow), item(Kind::Nsis, 10, State::Queued)]), 1) > 20.0);
    }

    #[test]
    fn rounds_and_learns() {
        assert_eq!(left_text(3.0), "a few seconds left");
        assert_eq!(left_text(21.0), "about 30 s left");
        assert_eq!(left_text(170.0), "about 3 min left");
        assert_eq!((learn(0, Duration::from_millis(200)), learn(30, Duration::from_secs(60))), (1, 40));
    }
}
