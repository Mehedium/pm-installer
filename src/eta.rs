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

/// How long an app or command should take on this PC, in seconds. `slowness` is
/// [`crate::pc::Pc::slowness`]: times on record are those of a good PC, wherever they were taken.
pub fn usual(job: &Job, slowness: f32) -> f32 {
    match job {
        Job::Command(c) if c.usual > 0 => c.usual as f32,
        Job::Command(_) => 3.0,
        Job::App(a) if a.usual > 0 => a.usual as f32 * slowness,
        Job::App(a) => guess(a) * slowness,
    }
}

/// Seconds on a good PC for an app that was never timed.
fn guess(app: &App) -> f32 {
    let (start, per_mb) = match app.kind {
        _ if app.portable => (2.0, 0.0),
        Kind::Inno | Kind::Nsis | Kind::Squirrel => (6.0, 0.12),
        Kind::Msi => (12.0, 0.15),
        Kind::Burn | Kind::InstallShield => (18.0, 0.3),
        Kind::Msix | Kind::Script => (8.0, 0.1),
        Kind::Unknown => (14.0, 0.15),
    };
    start + app.size() as f32 / 1e6 * per_mb
}

/// Seconds for a run that hasn't started. `copy_speed` is what the drive did last time, or 0.
pub fn before(jobs: &[Job], limit: usize, slowness: f32, copy_speed: f32) -> f32 {
    left(&Run { items: jobs.iter().cloned().map(Item::new).collect(), copy_speed, ..Run::default() }, limit, slowness)
}

/// Seconds until everything is over.
pub fn left(run: &Run, limit: usize, slowness: f32) -> f32 {
    // Finished ones tell whether this PC is quicker or slower than the times on record.
    let (mut real, mut thought) = (20.0, 20.0);
    for item in &run.items {
        // A command says nothing about how fast this PC installs.
        if let (State::Done { took, .. }, Job::App(_)) = (&item.state, &item.job) {
            real += took.as_secs_f32();
            thought += usual(&item.job, slowness);
        }
    }
    let pace = (real / thought).clamp(0.4, 4.0);
    let speed = if run.copy_speed > 0.0 { run.copy_speed } else { DRIVE };

    let mut places = vec![0f32; limit.max(1)];
    let (mut one_at_a_time, mut copied, mut end) = (0f32, 0f32, 0f32);
    let mut queue: Vec<(&Item, f32)> = Vec::new();
    let mut commands = 0.0;
    for item in &run.items {
        // What's left of a command with a window of its own is up to whoever sits in front of it.
        if item.facts.opened.is_some() {
            continue;
        }
        let expected = usual(&item.job, slowness) * pace;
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
        *place = from + usual(&item.job, slowness) * pace;
        end = end.max(*place);
        if !app.shares() {
            one_at_a_time = *place;
        }
    }
    end + commands
}

/// Whether there's anything to go by. Nobody knows how long a command takes that never ran before,
/// or one that has opened a window of its own.
pub fn known(run: &Run) -> bool {
    !run.items.iter().any(|i| matches!((&i.job, &i.state), (Job::Command(c), State::Running(_)) if c.usual == 0 || i.facts.opened.is_some()))
}

/// `about 3 min`. Rounded, since it's only ever an estimate.
pub fn text(seconds: f32) -> String {
    match seconds {
        s if s < 8.0 => "a few seconds".into(),
        s if s < 55.0 => format!("about {:.0} s", (s / 10.0).ceil() * 10.0),
        s if s < 3570.0 => format!("about {:.0} min", (s / 60.0).round().max(1.0)),
        s => format!("about {:.1} hours", s / 3600.0),
    }
}

/// The new usual time after another install, leaning towards what was known before. What it took
/// on this PC is turned into what a good PC would need.
pub fn learn(usual: u32, took: Duration, slowness: f32) -> u32 {
    let took = (took.as_secs_f32() / slowness).round().max(1.0) as u32;
    if usual == 0 { took } else { (usual * 2 + took).div_ceil(3) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::Record;
    use std::time::Instant;

    fn item(kind: Kind, usual: u32, state: State) -> Item {
        let files = vec![Record { path: "a".into(), size: 25_000_000, sha256: String::new() }];
        let app = App { id: "a".into(), name: "A".into(), file: "a".into(), kind, args: "/S".into(), silent: true, usual, files, ..App::default() };
        Item { state, ..Item::new(Job::App(app)) }
    }

    #[test]
    fn plays_the_queue_forward() {
        let run = |items: Vec<Item>| Run { items, ..Run::default() };
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1.0, "{a} instead of {b}");
        // One second to copy each, ten to install.
        let two = || vec![item(Kind::Nsis, 10, State::Queued), item(Kind::Nsis, 10, State::Queued)];
        near(left(&run(two()), 1, 1.0), 21.0);
        near(left(&run(two()), 2, 1.0), 12.0);
        // MSI packages can't share.
        near(left(&run(vec![item(Kind::Msi, 10, State::Queued), item(Kind::Msi, 10, State::Queued)]), 4, 1.0), 21.0);
        // Halfway through one, and never below zero for one that's late.
        let since = |s: u64| State::Running(Instant::now() - Duration::from_secs(s));
        near(left(&run(vec![item(Kind::Nsis, 10, since(5))]), 1, 1.0), 5.0);
        assert!(left(&run(vec![item(Kind::Nsis, 10, since(500))]), 1, 1.0) >= 1.5);
        assert_eq!(left(&run(vec![item(Kind::Nsis, 10, State::Failed)]), 1, 1.0), 0.0);
        // A PC that turns out to be slow makes the rest take longer.
        let slow = State::Done { took: Duration::from_secs(60), sure: true, restart: false };
        assert!(left(&run(vec![item(Kind::Nsis, 10, slow), item(Kind::Nsis, 10, State::Queued)]), 1, 1.0) > 20.0);
    }

    #[test]
    fn a_command_is_only_timed_until_its_window_opens() {
        use crate::book::Command;
        let command = |usual: u32, state: State| Item { state, ..Item::new(Job::Command(Command { usual, ..Command::default() })) };
        let going = || State::Running(Instant::now() - Duration::from_secs(4));
        let run = |items: Vec<Item>| Run { items, ..Run::default() };
        let one = run(vec![command(10, going()), command(5, State::Queued)]);
        assert!(known(&one) && (left(&one, 1, 1.0) - 11.0).abs() < 1.0);
        assert!(!known(&run(vec![command(0, going())])) && known(&run(vec![command(0, State::Queued)])));
        let mut open = command(10, going());
        open.facts.opened = Some(Duration::from_secs(3));
        let one = run(vec![open, command(5, State::Queued)]);
        assert!(!known(&one) && left(&one, 1, 1.0) == 5.0);
    }

    #[test]
    fn fits_the_pc_before_it_starts() {
        let jobs = [item(Kind::Nsis, 10, State::Queued).job, item(Kind::Nsis, 0, State::Queued).job];
        let (good, weak) = (before(&jobs, 4, 1.0, 0.0), before(&jobs, 1, 2.0, 0.0));
        assert!(weak > good * 2.0, "{good} on a good PC, {weak} on a weak one");
        // 50 MB from a very slow drive.
        assert!(before(&jobs, 4, 1.0, 1e6) > 50.0);
        assert_eq!(before(&[], 4, 1.0, 0.0), 0.0);
        // Timed on a PC twice as slow, so a good one needs half of it.
        assert_eq!(learn(0, Duration::from_secs(60), 2.0), 30);
    }

    #[test]
    fn rounds_and_learns() {
        assert_eq!([3.0, 21.0, 170.0, 5400.0].map(text), ["a few seconds", "about 30 s", "about 3 min", "about 1.5 hours"]);
        assert_eq!((learn(0, Duration::from_millis(200), 1.0), learn(30, Duration::from_secs(60), 1.0)), (1, 40));
    }
}
