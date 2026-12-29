//! How fast a drive writes and reads one large file from start to end, past the cache of the system.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    time::Instant,
};

use super::{End, Plot, Progress, Series, median};
use crate::{lang::tr, tf};

const BLOCK: usize = 1 << 20;
/// Where unbuffered memory must begin. No drive in use needs more.
const ALIGNED: usize = 64 << 10;
/// Seconds between two points of the chart.
const POINT: f64 = 0.02;
/// The places of reading and writing in the chart palette.
pub const READ: usize = 2;
pub const WRITE: usize = 1;
const FOLDER: &str = "ResourceMon-DiskTest-";

pub struct Setup {
    /// Where the drive is mounted.
    pub drive: PathBuf,
    /// Where all drives are.
    pub mounts: Vec<PathBuf>,
    pub blocks: usize,
    pub passes: usize,
}

pub fn speeds(series: Vec<Series>) -> Plot {
    Plot::new(tr("Speed"), "MB/s", "s", series)
}

pub fn run(progress: &Progress, setup: &Setup) -> Result<(), End> {
    let place = place(&setup.drive, &setup.mounts, std::env::home_dir());
    tidy(&place);
    let mut memory = vec![0_u8; BLOCK + ALIGNED];
    let start = memory.as_ptr().align_offset(ALIGNED);
    let block = &mut memory[start..start + BLOCK];
    // Drives could store something regular in less space.
    let mut random = 0x9e37_79b9_7f4a_7c15_u64;
    for bytes in block.as_chunks_mut::<8>().0 {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        *bytes = random.to_le_bytes();
    }
    let (mut writes, mut reads) = (Vec::new(), Vec::new());
    progress.update(|findings| {
        findings.plots = vec![speeds(Vec::new())];
    });
    for pass in 1..=setup.passes {
        progress.check()?;
        let folder = tempfile::Builder::new().prefix(FOLDER).tempdir_in(&place);
        let folder = folder.map_err(failed)?;
        let mut file = open(&folder.path().join("test.tmp")).map_err(failed)?;
        let mut phase = |name: &str, dashed| {
            progress.update(|findings| {
                findings.step = tf!(
                    "{name}, pass {pass} of {passes}",
                    name,
                    pass,
                    passes = setup.passes
                );
                let name = format!("{name} {pass}");
                let color = match (setup.passes, dashed) {
                    (1, true) => WRITE,
                    (1, false) => READ,
                    _ => pass - 1,
                };
                let series = Series::new(name, color, dashed);
                findings.plots[0].series.push(series);
            });
            measure(&mut file, block, setup.blocks, dashed, progress)
        };
        writes.push(phase(tr("Write"), true)?);
        reads.push(phase(tr("Read"), false)?);
        progress.update(|findings| {
            let line = |name: &str, speeds: &[f64]| {
                let least = speeds.iter().copied().fold(f64::INFINITY, f64::min);
                let most = speeds.iter().copied().fold(0.0, f64::max);
                let middle = median(speeds);
                let mut text = format!("{middle:.0} MB/s");
                if speeds.len() > 1 {
                    text += &format!("\n{least:.0}–{most:.0} MB/s");
                }
                (name.to_owned(), text)
            };
            findings.lines = vec![
                line(tr("Read"), &reads),
                line(tr("Write"), &writes),
                (tr("Passes").into(), pass.to_string()),
            ];
        });
        drop(file);
        folder.close().map_err(failed)?;
    }
    Ok(())
}

fn failed(error: io::Error) -> End {
    End::Failed(tf!("The drive cannot be tested: {error}.", error))
}

/// Megabytes a second for the whole file.
fn measure(
    file: &mut File,
    block: &mut [u8],
    blocks: usize,
    write: bool,
    progress: &Progress,
) -> Result<f64, End> {
    file.rewind().map_err(failed)?;
    let speed = |blocks: usize, seconds: f64| (blocks * BLOCK) as f64 / seconds.max(1e-9) / 1e6;
    let started = Instant::now();
    let (mut before, mut since) = (0.0, 0);
    for done in 1..=blocks {
        // shortcut: a request that hangs in the drive cannot be stopped, use overlapped ones if that happens.
        progress.check()?;
        if write {
            file.write_all(block).map_err(failed)?;
        } else {
            file.read_exact(block).map_err(failed)?;
        }
        if write && done == blocks {
            file.sync_all().map_err(failed)?;
        }
        since += 1;
        let now = started.elapsed().as_secs_f64();
        if now - before >= POINT || done == blocks {
            let value = speed(since, now - before);
            progress.update(|findings| {
                if let Some(series) = findings.plots[0].series.last_mut() {
                    if series.points.is_empty() {
                        series.points.push([0.0, value]);
                    }
                    series.points.push([now, value]);
                }
            });
            (before, since) = (now, 0);
        }
    }
    Ok(speed(blocks, started.elapsed().as_secs_f64()))
}

/// A folder on this drive where the user may write.
fn place(drive: &Path, mounts: &[PathBuf], home: Option<PathBuf>) -> PathBuf {
    let on = |home: &Path, mount: &Path| home.starts_with(mount) && mount.starts_with(drive);
    // On Windows anyone may make a folder at the top of a drive.
    let home = home.filter(|home| {
        // Another drive can be mounted between them, and would be the one that is tested.
        let mut others = mounts.iter().filter(|mount| *mount != drive);
        cfg!(not(windows)) && on(home, drive) && !others.any(|mount| on(home, mount))
    });
    home.unwrap_or_else(|| drive.to_owned())
}

/// Removes the empty folder of a test that ended with the program. The file in it is gone by itself.
fn tidy(place: &Path) {
    let folders = fs::read_dir(place).into_iter().flatten().flatten();
    for folder in folders {
        if folder.file_name().to_string_lossy().starts_with(FOLDER) {
            // Fails if anything is in it, which is right.
            let _ = fs::remove_dir(folder.path());
        }
    }
}

/// A new file past the cache of the system, that is gone when it closes, whatever happens to this program.
fn open(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const WRITE_THROUGH: u32 = 0x8000_0000;
        const NO_BUFFERING: u32 = 0x2000_0000;
        const DELETE_ON_CLOSE: u32 = 0x0400_0000;
        options.share_mode(0);
        options.custom_flags(WRITE_THROUGH | NO_BUFFERING | DELETE_ON_CLOSE);
        options.open(path)
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;

        use rustix::fs::OFlags;
        options.custom_flags((OFlags::DIRECT | OFlags::DSYNC).bits() as i32);
        let file = options.open(path)?;
        fs::remove_file(path)?;
        Ok(file)
    }
    #[cfg(target_os = "macos")]
    {
        let file = options.open(path)?;
        fs::remove_file(path)?;
        rustix::fs::fcntl_nocache(&file, true)?;
        Ok(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn the_home_folder_is_used_only_on_its_own_drive() {
        let at = |drive: &str, mounts: &[&str]| {
            let mounts: Vec<PathBuf> = mounts.iter().map(Into::into).collect();
            place(Path::new(drive), &mounts, Some("/home/me".into()))
        };
        assert_eq!(at("/", &["/", "/boot"]), Path::new("/home/me"));
        assert_eq!(at("/", &["/", "/home"]), Path::new("/"));
        assert_eq!(at("/home", &["/", "/home"]), Path::new("/home/me"));
        assert_eq!(at("/data", &["/", "/data"]), Path::new("/data"));
    }

    #[test]
    fn a_small_file_is_written_and_read_and_gone() {
        let folder = tempfile::tempdir().unwrap();
        let left = folder.path().join(format!("{FOLDER}left"));
        let used = folder.path().join(format!("{FOLDER}used"));
        fs::create_dir(&left).unwrap();
        fs::create_dir(&used).unwrap();
        fs::write(used.join("file"), "").unwrap();
        let setup = Setup {
            drive: folder.path().into(),
            mounts: Vec::new(),
            blocks: 8,
            passes: 2,
        };
        let progress = Progress::default();
        match run(&progress, &setup) {
            // Some file systems, such as one in memory, have no way past the cache.
            Err(End::Failed(text)) if cfg!(target_os = "linux") => return println!("{text}"),
            ended => ended.unwrap(),
        }
        let findings = progress.findings();
        assert_eq!(findings.lines[2].1, "2");
        assert_eq!(findings.plots[0].series.len(), 4);
        assert!(!left.exists() && used.exists());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_stopped_test_leaves_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let setup = Setup {
            drive: folder.path().into(),
            mounts: Vec::new(),
            blocks: 8,
            passes: 1,
        };
        let progress = Progress::default();
        progress.stop();
        assert!(matches!(run(&progress, &setup), Err(End::Stopped)));
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }
}
