//! Integration tests that exercise the binary end-to-end against a temp dir.

use assert_cmd::Command;
use predicates::prelude::*;

fn isolated_cmd() -> Command {
    let dir = tempfile::tempdir().unwrap();
    let mut cmd = Command::cargo_bin("llamacpp-manager").unwrap();
    cmd.env("LLAMA_HOME", dir.path())
        .env("HOME", dir.path())
        .env_remove("GITHUB_TOKEN");
    cmd
}

#[test]
fn help_prints_banner_and_commands() {
    isolated_cmd()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("llama.cpp"));
}

#[test]
fn config_show_works_in_isolated_home() {
    isolated_cmd()
        .args(["config", "show"])
        .assert()
        .success()
        .stdout(predicate::str::contains("home:"));
}

#[test]
fn preset_seeds_example_on_first_run() {
    isolated_cmd()
        .args(["preset", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("example"));
}

#[test]
fn unknown_command_fails() {
    isolated_cmd().arg("frobnicate").assert().failure();
}

#[test]
fn completions_bash_emits_script() {
    isolated_cmd()
        .args(["completions", "bash"])
        .assert()
        .success()
        .stdout(predicate::str::contains("_llamacpp"));
}

#[test]
fn doctor_runs_in_isolated_home() {
    isolated_cmd().args(["doctor"]).assert().success();
}

#[test]
fn home_flag_overrides_data_dir() {
    let dir = tempfile::tempdir().unwrap();
    let custom = dir.path().join("custom-home");
    let mut cmd = Command::cargo_bin("llamacpp-manager").unwrap();
    cmd.env_remove("LLAMA_HOME")
        .env("HOME", dir.path())
        .args(["--home", custom.to_str().unwrap(), "config", "get", "home"])
        .assert()
        .success()
        .stdout(predicate::str::contains(custom.to_str().unwrap()));
}
