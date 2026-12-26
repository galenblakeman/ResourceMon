//! How fast one thread reads, writes and copies memory, and how long it waits for one value.

use std::{hint::black_box, time::Instant};

use super::{End, Plot, Progress, Series, median};
use crate::{lang::tr, tf};

const PASSES: usize = 10;
/// Numbers of four bytes in each of the two buffers: 256 MiB.
pub const LENGTH: usize = 64 << 20;
/// Free memory that must be there, so that the test does not push other programs out.
const NEEDED: u64 = 2 << 30;
const BLOCK: usize = 1 << 20;
/// One value in each 64 bytes, which is what processors fetch at once.
const STEP: usize = 16;
const JUMPS: usize = 1 << 20;

pub fn speeds() -> Plot {
    let series = vec![
        Series::new(tr("Read"), 1, false),
        Series::new(tr("Write"), 2, true),
        Series::new(tr("Copy"), 5, true),
    ];
    Plot::new(tr("Speed by pass"), "GB/s", "", series)
}

pub fn run(progress: &Progress, available: u64, length: usize) -> Result<(), End> {
    if available < NEEDED {
        let text =
            tr("This test needs 2 GB of available memory, so that other programs keep theirs.");
        return Err(End::Failed(text.into()));
    }
    let names = [tr("Read"), tr("Write"), tr("Copy")];
    progress.update(|findings| {
        findings.step = tr("Preparing").into();
        findings.plots = vec![speeds()];
    });
    let mut from = vec![1_u32; length];
    let mut to = vec![2_u32; length];
    let mut all = [const { Vec::new() }; 3];
    // The first one is only to wake the processor up.
    for pass in 0..=PASSES {
        let measured = [
            read(&from, progress)?,
            write(&mut to, pass as u32, progress)?,
            copy(&from, &mut to, progress)?,
        ];
        if pass == 0 {
            continue;
        }
        progress.update(|findings| {
            findings.step = tf!("Speed, pass {pass} of {PASSES}", PASSES, pass);
            for ((speeds, speed), series) in all
                .iter_mut()
                .zip(measured)
                .zip(&mut findings.plots[0].series)
            {
                speeds.push(speed);
                series.points.push([pass as f64, speed]);
            }
            findings.lines = names
                .iter()
                .zip(&all)
                .map(|(name, speeds)| ((*name).into(), format!("{:.1} GB/s", median(speeds))))
                .collect();
        });
    }
    chain(&mut from, progress)?;
    let mut waits = Vec::new();
    let (mut at, _) = follow(&from, 0, JUMPS / 256, progress)?;
    for pass in 1..=PASSES {
        progress.update(|findings| {
            findings.step = tf!("Latency, pass {pass} of {PASSES}", PASSES, pass)
        });
        let (next, wait) = follow(&from, at, JUMPS, progress)?;
        at = next;
        waits.push(wait);
    }
    progress.update(|findings| {
        let wait = tf!("{median} ns", median = format!("{:.1}", median(&waits)));
        findings.lines.push((tr("Latency").into(), wait));
    });
    Ok(())
}

fn speed(numbers: usize, started: Instant) -> f64 {
    (numbers * size_of::<u32>()) as f64 / started.elapsed().as_secs_f64().max(1e-9) / 1e9
}

fn read(from: &[u32], progress: &Progress) -> Result<f64, End> {
    let mut sums = [0_u32; 32];
    let started = Instant::now();
    for block in from.chunks(BLOCK) {
        progress.check()?;
        for some in block.as_chunks::<32>().0 {
            for (sum, value) in sums.iter_mut().zip(some) {
                *sum = sum.wrapping_add(*value);
            }
        }
    }
    let speed = speed(from.len(), started);
    black_box(sums);
    Ok(speed)
}

fn write(to: &mut [u32], value: u32, progress: &Progress) -> Result<f64, End> {
    let started = Instant::now();
    for block in to.chunks_mut(BLOCK) {
        progress.check()?;
        black_box(block).fill(value);
    }
    Ok(speed(to.len(), started))
}

/// Counts what is read and what is written.
fn copy(from: &[u32], to: &mut [u32], progress: &Progress) -> Result<f64, End> {
    let started = Instant::now();
    for (from, to) in from.chunks(BLOCK).zip(to.chunks_mut(BLOCK)) {
        progress.check()?;
        black_box(to).copy_from_slice(from);
    }
    Ok(speed(2 * from.len(), started))
}

/// Makes each place name the next one, in an order that the processor cannot guess, through all of them once.
fn chain(places: &mut [u32], progress: &Progress) -> Result<(), End> {
    let count = places.len() / STEP;
    for index in 0..count {
        places[index * STEP] = (index * STEP) as u32;
    }
    let mut random = 527_u64;
    for index in (1..count).rev() {
        if index % BLOCK == 0 {
            progress.check()?;
        }
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        // Never itself, which makes one large circle of them (Sattolo).
        let other = (random % index as u64) as usize;
        places.swap(index * STEP, other * STEP);
    }
    Ok(())
}

/// Where the jumps end, and nanoseconds for each.
fn follow(
    places: &[u32],
    mut at: usize,
    jumps: usize,
    progress: &Progress,
) -> Result<(usize, f64), End> {
    progress.check()?;
    let started = Instant::now();
    for _ in 0..jumps {
        at = places[at] as usize;
    }
    let wait = started.elapsed().as_nanos() as f64 / jumps as f64;
    Ok((black_box(at), wait))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_run_measures_everything() {
        let progress = Progress::default();
        run(&progress, NEEDED, 4 * BLOCK).unwrap();
        let findings = progress.findings();
        let names: Vec<&str> = findings.lines.iter().map(|(name, _)| &**name).collect();
        assert_eq!(names, ["Read", "Write", "Copy", "Latency"]);
        let series = &findings.plots[0].series;
        assert!(series.iter().all(|one| one.points.len() == PASSES));
        assert!(
            series
                .iter()
                .flat_map(|one| &one.points)
                .all(|at| at[1] > 0.0)
        );
    }

    #[test]
    fn the_chain_visits_every_place_once() {
        let mut places = vec![0; 1_000 * STEP];
        chain(&mut places, &Progress::default()).unwrap();
        let mut at = 0;
        for jump in 1..=1_000 {
            at = places[at] as usize;
            assert_eq!(at == 0, jump == 1_000);
        }
    }

    #[test]
    fn little_memory_and_a_stop_end_it() {
        let progress = Progress::default();
        assert!(matches!(run(&progress, 1, BLOCK), Err(End::Failed(_))));
        progress.stop();
        assert!(matches!(run(&progress, NEEDED, BLOCK), Err(End::Stopped)));
    }
}
