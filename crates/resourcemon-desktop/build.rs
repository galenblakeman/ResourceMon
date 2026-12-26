//! Gives the Windows program its icon, name and version, and lists what the programs are made of.

use std::{collections::BTreeSet, env, fs, path::Path, process::Command};

fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=assets/icon.ico");
    list_packages()?;
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/icon.ico")
            .set("FileDescription", "ResourceMon")
            .set("ProductName", "ResourceMon")
            .compile()?;
    }
    Ok(())
}

/// Writes a line with the name, the version and the license of each package in the programs for this system.
fn list_packages() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=../../Cargo.lock");
    let mut tree = Command::new(env::var_os("CARGO").expect("set by Cargo"));
    tree.args("tree --locked --edges normal --prefix none".split(' '));
    tree.args(["--format", "{p}|{l}"]);
    tree.args(["--target", &env::var("TARGET").expect("set by Cargo")]);
    for program in ["desktop", "cli", "mcp", "service"] {
        println!("cargo::rerun-if-changed=../resourcemon-{program}/Cargo.toml");
        tree.args(["--package", &format!("resourcemon-{program}")]);
    }
    let answer = tree.output()?;
    let error = String::from_utf8_lossy(&answer.stderr);
    assert!(answer.status.success(), "cargo tree failed: {error}");
    let text = String::from_utf8_lossy(&answer.stdout);
    let packages: BTreeSet<_> = text
        .lines()
        .filter_map(|line| {
            let (package, license) = line.trim_end_matches(" (*)").split_once('|')?;
            let mut words = package.split(' ');
            let (name, version) = (words.next()?, words.next()?.trim_start_matches('v'));
            let own = name.starts_with("resourcemon-");
            (!own).then_some([name, version, license])
        })
        .collect();
    let folder = env::var_os("OUT_DIR").expect("set by Cargo");
    fs::write(
        Path::new(&folder).join("packages.txt"),
        String::from_iter(packages.iter().map(|package| package.join("|") + "\n")),
    )
}
