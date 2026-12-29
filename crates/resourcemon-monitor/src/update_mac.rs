//! Replaces ResourceMon.app with a newer one, on a Mac.

use std::{
    env, fs, io,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use rustix::fs::{Access, CWD, RenameFlags, access, renameat_with};

/// Signed with a certificate that Apple gave out. That it is ours is what the signature of the archive says.
const SIGNED_BY_APPLE: &str = "-R=anchor apple generic";
/// Opens the app `$2` once the program `$1` has ended. Gives up after five minutes, because the user can keep it open.
const REOPEN: &str = r#"i=0
while kill -0 "$1" 2>/dev/null; do
    i=$((i + 1))
    [ "$i" -lt 1500 ] || exit 1
    sleep 0.2
done
exec /usr/bin/open "$2""#;

/// The app that this program is a part of, if it can be replaced. It cannot in a folder of someone else, on a disk image, or
/// while macOS runs a downloaded app from a read-only copy.
pub fn app() -> Option<PathBuf> {
    // Homebrew starts the command line through a link.
    let app = bundle(&env::current_exe().ok()?.canonicalize().ok()?)?;
    let writable = |path: &Path| access(path, Access::WRITE_OK).is_ok();
    (writable(&app) && writable(app.parent()?)).then_some(app)
}

fn bundle(program: &Path) -> Option<PathBuf> {
    let contents = program.parent()?.parent()?;
    let app = contents.parent()?;
    let whole = program.parent()?.ends_with("Contents/MacOS") && app.extension()? == "app";
    whole.then(|| app.to_owned())
}

/// Puts the app from the archive in the place of `app`. Until the last step nothing has changed, and that step cannot be
/// left half done. A running program keeps its old files until it ends.
pub fn replace(app: &Path, archive: &[u8]) -> io::Result<()> {
    replace_if(SIGNED_BY_APPLE, app, archive)
}

fn replace_if(signed: &str, app: &Path, archive: &[u8]) -> io::Result<()> {
    let folder = app.parent().ok_or(io::ErrorKind::NotFound)?;
    // Beside the app, because only on the same disk the two can change places. Removes itself, with the old app in the end.
    let work = tempfile::Builder::new()
        .prefix(".ResourceMon-update-")
        .tempdir_in(folder)?;
    let zip = work.path().join("update.zip");
    fs::write(&zip, archive)?;
    run(Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .args([&zip, work.path()]))?;
    let new = work.path().join("ResourceMon.app");
    run(Command::new("/usr/bin/codesign")
        .args(["--verify", "--strict", "--deep", signed])
        .arg(&new))?;
    renameat_with(CWD, &new, CWD, app, RenameFlags::EXCHANGE)?;
    Ok(())
}

/// Opens the app again as soon as this program has ended.
pub fn reopen(app: &Path) -> io::Result<()> {
    waiting(std::process::id(), app).spawn().map(drop)
}

fn waiting(program: u32, app: &Path) -> Command {
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", REOPEN, "sh", &program.to_string()])
        .arg(app)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Otherwise macOS can end it together with the app.
        .process_group(0);
    command
}

fn run(command: &mut Command) -> io::Result<()> {
    let output = command.stdin(Stdio::null()).output()?;
    if output.status.success() {
        return Ok(());
    }
    let problem = String::from_utf8_lossy(&output.stderr);
    let problem: String = problem.trim().chars().take(500).collect();
    Err(io::Error::other(problem))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An app that is not signed, with one file to know it by.
    fn plain_app(folder: &Path, content: &str) -> PathBuf {
        let app = folder.join("ResourceMon.app");
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::write(app.join("Contents/MacOS/resourcemon"), content).unwrap();
        app
    }

    fn packed(app: &Path) -> Vec<u8> {
        let folder = tempfile::tempdir().unwrap();
        let zip = folder.path().join("app.zip");
        run(Command::new("/usr/bin/ditto")
            .args(["-c", "-k", "--keepParent"])
            .args([app, &zip]))
        .unwrap();
        fs::read(zip).unwrap()
    }

    fn names(folder: &Path) -> Vec<String> {
        let entries = fs::read_dir(folder).unwrap();
        entries
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect()
    }

    /// The same with a signature that is good for this Mac only, which no certificate stands behind.
    fn signed_app(folder: &Path) -> PathBuf {
        let app = plain_app(folder, "new");
        fs::copy("/usr/bin/true", app.join("Contents/MacOS/resourcemon")).unwrap();
        let about = r#"<plist version="1.0"><dict>
            <key>CFBundleIdentifier</key><string>test.resourcemon</string>
            <key>CFBundleExecutable</key><string>resourcemon</string>
            </dict></plist>"#;
        fs::write(app.join("Contents/Info.plist"), about).unwrap();
        run(Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-"])
            .arg(&app))
        .unwrap();
        app
    }

    const SIGNED_FOR_THE_TEST: &str = "-R=identifier test.resourcemon";

    #[test]
    fn a_signed_app_takes_the_place_of_the_old_one() {
        let source = tempfile::tempdir().unwrap();
        let archive = packed(&signed_app(source.path()));
        let folder = tempfile::tempdir().unwrap();
        let app = plain_app(folder.path(), "old");
        replace_if(SIGNED_FOR_THE_TEST, &app, &archive).unwrap();
        assert!(app.join("Contents/Info.plist").is_file());
        assert_ne!(
            fs::read(app.join("Contents/MacOS/resourcemon")).unwrap(),
            b"old"
        );
        assert_eq!(names(folder.path()), ["ResourceMon.app"], "nothing is left");
    }

    #[test]
    fn the_old_app_stays_when_the_new_one_is_refused() {
        let source = tempfile::tempdir().unwrap();
        let unsigned = packed(&plain_app(source.path(), "new"));
        let source = tempfile::tempdir().unwrap();
        let signed = signed_app(source.path());
        let without_certificate = packed(&signed);
        fs::write(signed.join("Contents/Info.plist"), "changed").unwrap();
        let changed = packed(&signed);

        let folder = tempfile::tempdir().unwrap();
        let app = plain_app(folder.path(), "old");
        for (signed, archive) in [
            (SIGNED_BY_APPLE, without_certificate.as_slice()),
            (SIGNED_FOR_THE_TEST, &changed),
            (SIGNED_FOR_THE_TEST, &unsigned),
            (SIGNED_FOR_THE_TEST, b"not an archive"),
            (SIGNED_FOR_THE_TEST, b""),
        ] {
            replace_if(signed, &app, archive).unwrap_err();
            let program = fs::read_to_string(app.join("Contents/MacOS/resourcemon"));
            assert_eq!(program.unwrap(), "old");
            assert_eq!(names(folder.path()), ["ResourceMon.app"]);
        }
    }

    #[test]
    fn only_a_program_inside_an_app_has_one() {
        let of = |program: &str| bundle(Path::new(program));
        let app = Some(PathBuf::from("/Applications/ResourceMon.app"));
        assert_eq!(
            of("/Applications/ResourceMon.app/Contents/MacOS/resourcemon"),
            app
        );
        for other in [
            "/usr/local/bin/resourcemon",
            "/resourcemon",
            "/src/target/release/resourcemon",
            "/Applications/ResourceMon.app/Contents/Resources/resourcemon",
            "/Applications/ResourceMon/Contents/MacOS/resourcemon",
        ] {
            assert_eq!(of(other), None, "{other}");
        }
        assert_eq!(super::app(), None, "the program of the tests is in no app");
    }

    #[test]
    fn the_app_is_opened_only_after_the_program_ended() {
        let mut program = Command::new("/bin/sleep").arg("60").spawn().unwrap();
        // `open` fails for an app that does not exist, so nothing starts.
        let mut helper = waiting(program.id(), Path::new("/nowhere/ResourceMon.app"))
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(600));
        assert!(helper.try_wait().unwrap().is_none(), "it did not wait");
        program.kill().unwrap();
        program.wait().unwrap();
        assert!(!helper.wait().unwrap().success());
    }
}
