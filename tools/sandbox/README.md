# SA-033: disposable Windows ACL validation

Run from the repository root with Windows PowerShell 5.1. Windows Sandbox must
already be enabled; close any existing sandbox first:

```powershell
.\tools\sandbox\validate.ps1 -TimeoutSeconds 900
```

Use the machine's approved PowerShell execution policy. The launcher does not
enable Windows features, elevate, change host ACLs or execute the test binary on
the host. It builds with Rust `1.98.1-x86_64-pc-windows-msvc`, `--release --locked`
and `--no-run`. It then launches the Windows Sandbox executable directly.

## Isolation

- A GUID-named staging directory contains only the test executable, runner scripts,
  a per-run manifest and results. No repository, home or personal folder is mapped.
- Input is read only. Only the dedicated output directory is writable from the
  guest. Networking, clipboard, microphone, camera and printer redirection are
  disabled. See Microsoft's [Windows Sandbox configuration documentation](https://learn.microsoft.com/en-us/windows/security/application-security/application-isolation/windows-sandbox/windows-sandbox-configure-using-wsb-file).
- Before any copy, directory creation or test execution, the guest requires an
  actual Windows token named `WDAGUtilityAccount`, a SID different from the host's
  recorded SID, a valid run manifest and running `CExecSvc`. `USERNAME` is ignored.
  Missing evidence means refusal; there is no force/override option.
- The Rust tests repeat that check before touching folders or profiles, including
  when invoked directly. Windows is located through `GetWindowsDirectoryW`, not
  through `PATH` or `SystemRoot`. The check-only entry point never executes tests.
- Test folders are under `C:\work\temp` in the guest. AppContainer profiles and
  their data belong to the guest account. Close the sandbox to discard them.

These checks prevent accidental execution on the initiating account; they are
not remote attestation or a defense against an administrator altering the runner,
manifest or guest. The Windows Sandbox boundary provides the isolation. The
service/token checks are deliberately conservative and still need confirmation
on supported Windows Sandbox versions; a refusal must be investigated, not bypassed.

## Result contract

Only the eight ignored `permissions::in_sandbox::` tests are selected, serially.
Discovery must match the exact allowlist in `common.ps1`. General `sandbox::` and
`plugins::` tests, including the internet-dependent test, are not selected.

The launcher prints the evidence directory and waits up to `TimeoutSeconds`
(30–3600 seconds, default 900). The guest closes `results.txt` before publishing
`result.json` via a sibling temporary file and rename. Acceptance requires:

1. Protocol version and run ID match this invocation.
2. Status is `passed`, native exit code is zero, exactly eight tests passed and
   there is no runner error.
3. The libtest log independently contains the successful eight-test summary.

An exception, failed/empty/unexpected suite, incomplete/invalid/stale result,
early sandbox exit or timeout fails the launcher (nonzero exit when invoked with
`powershell.exe -File`). Artifacts are preserved on success and failure. The
launcher does not terminate an unrelated process or automatically delete the
evidence. On failure, inspect the printed directory and close the sandbox before
retrying. No completion marker or successful launch alone counts as a pass.

**A runner PASS does not close SA-033.** R1, R2 and R5 include exploratory
`OBSERVADO` output that must be reviewed. exFAT/FAT32, partial propagation to
descendants (R4), complete Settings/crash/restart flows and manual UI validation
remain outside these eight tests. Do not use `cargo test -- --ignored` on a
personal account; older sandbox/plugin tests do not have this runner's guard.

## Host-safe runner regressions

```powershell
.\tools\sandbox\test-runner.ps1
```

No Pester dependency. Tests use synthetic identity/result data and disposable text
files only; they do not launch Windows Sandbox, the application or ACL tests.
Coverage includes spoofed `USERNAME`, same host/guest SID, absent service/manifest,
incorrect discovery, stale/incomplete/failed results, XML escaping and map limits,
timeout, early exit and successful completion after guest exit.

## Validation recorded for this change (2026-12-22)

- Windows PowerShell 5.1: 28 host-safe runner checks passed; all four scripts parsed.
- Guest entry point refused a direct host invocation with no sandbox manifest.
  Launcher refused this machine because `WindowsSandbox.exe` is unavailable.
- MSVC `cargo check --locked`, `cargo clippy --locked --all-targets -- -D warnings`
  and `cargo build --release --locked` passed. The final Clippy run used
  `CARGO_INCREMENTAL=0` and emitted no warnings (an earlier incremental run fell
  back from hard links to copies).
- Safe debug test suite: 244 passed, 0 failed, 1 ignored, 26 filtered out, using
  `cargo test --locked -- --skip sandbox:: --skip plugins::` (MSVC, as above).
- Safe release suite with `--test-threads=1`: 244 passed, 0 failed, 1 ignored,
  26 filtered out. The release test binary containing all eight ignored checks
  compiled; discovery listed all eight in the debug test binary without running them.
- Earlier parallel runs failed once in debug and once in release (243 passed,
  1 failed): `an_unreadable_record_is_unknown_not_clean` and one case in
  `a_removal_says_when_something_else_still_opens_the_folder` both use
  `Temp::new("unknown")`. Their fixture paths include the process ID but no unique
  per-test suffix, so they can delete/replace each other's synthetic ledger
  (observed errors 32 and 2). The failing test passed alone; the full safe debug
  rerun and serial release suite passed. This pre-existing test-fixture collision
  was still open at that checkpoint; it is fixed by the fixture follow-up below.
  No ACL implementation or production retry was changed.
- `check-exe.ps1` passed on the locally built release executable.
- `cargo fmt --check` remains failing on pre-existing repository-wide formatting
  (first reported difference: `build.rs:45`). No mass formatting was applied.
- **Real Windows Sandbox execution: NOT RUN.** No host folder permissions or
  AppContainer profiles were changed by this validation. Release-vault, GUI,
  Narrator and DPI behavior were not exercised.

## SA-033 fake-backend fixture isolation follow-up (2026-12-22)

The shared `Temp` fixture in `src/permissions/tests.rs` now uses a process-wide
atomic counter in addition to the PID and label. `create_dir` exclusively claims
each candidate; `AlreadyExists` selects another candidate without deleting or
reusing the old directory/file. Other I/O errors still fail immediately. Fixture
creation no longer calls `remove_dir_all`; `Drop` only cleans the directory that
that fixture successfully created. Labels cannot contain path separators and
the allocation root must be absolute.

Three regression tests cover overlapping same-label lifetimes, eight simultaneous
same-label workers retaining separate ledgers, and pre-existing directory/file
candidates remaining byte-identical after a different candidate is allocated and
dropped. The first two failed against the old fixture and pass with the fix.
All data is synthetic; no ACL APIs or AppContainer profiles are involved.

MSVC `1.98.1-x86_64-pc-windows-msvc` validation:

- Safe debug and release suites each passed **254 tests, 0 failed, 1 ignored,
  26 filtered out**, with `--test-threads=8`.
- All **44** fake-backend/read-only permission tests passed in **five consecutive
  runs per profile** (debug and release), with `--test-threads=16`.
- `cargo check --locked`, `cargo clippy --locked --all-targets -- -D warnings`
  (`CARGO_INCREMENTAL=0`), `cargo build --release --locked` and `check-exe.ps1`
  passed. No dependency or version change.
- `cargo fmt --check` still fails on repository-wide pre-existing formatting,
  starting at `build.rs:45`; no mass formatting was applied.

To repeat the parallel safe suites:

```powershell
cargo +1.98.1-x86_64-pc-windows-msvc test --locked -- --skip sandbox:: --skip plugins:: --test-threads=8 --quiet
cargo +1.98.1-x86_64-pc-windows-msvc test --release --locked -- --skip sandbox:: --skip plugins:: --test-threads=8 --quiet
```

The previous serial workaround is no longer required for this fixture collision.
This does not validate real ACLs, the Windows Sandbox guest or manual UX and does
not close SA-033. Do not remove the sandbox/plugin exclusions on a personal account.
