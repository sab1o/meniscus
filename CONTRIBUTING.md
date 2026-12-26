# Working on Meniscus

There is no licence yet: all rights to the code stay with its author. Ideas and
[reports of what is wrong](https://github.com/sab1o/meniscus/issues/new/choose) are welcome today. **Ask in an issue before you write code:** without a licence it is
not settled under which terms it could be taken in.

## What you need

Windows 11 on a 64-bit Intel or AMD processor, and:

| | Folder | What is in it |
|---|---|---|
| [Rust](https://rustup.rs) | 1.96.0, the version it was built with | `rustup toolchain install 1.96.0-x86_64-pc-windows-gnu` |
| GCC and `windres` | [WinLibs](https://winlibs.com), POSIX threads, UCRT | `winget install BrechtSanders.WinLibs.POSIX.UCRT` |
| [Git for Windows](https://gitforwindows.org) | its Git Bash runs the `.sh` scripts | `winget install Git.Git` |
| [Node](https://nodejs.org), only for charts and summaries | 20 or newer | `winget install OpenJS.NodeJS.LTS` |

Open a new terminal afterwards. `rustc -V`, `gcc --version` and `windres --version` should all answer.

With another Rust as your usual one: `rustup override set 1.96.0-x86_64-pc-windows-gnu` in this folder.

## Build it

Once, while you are online, for the packages that `Cargo.lock` names:

    cargo fetch --locked

Then, in Git Bash. None of it needs the network:

| | | |
|---|---|---|
| to work on it | `. dev/env.sh` and then `build` | quick to build, a little slower to run. Lands in `target/quick` |
| all tests | `bash dev/tests.sh` | ends with an error when one fails, or one crate does not build |
| install what you built | `powershell -NoProfile -ExecutionPolicy Bypass -File dev/install.ps1` | in place of the installed one. `-Remove` takes it away again |
| a setup of your own | `powershell -NoProfile -ExecutionPolicy Bypass -File dev/setup.ps1` | as a release is built, takes minutes. Not signed, and never asks for updates |

`dev/release.ps1` makes the real release. It needs the owner's private key, so it works for nobody else. No other part of building does.

For a release, install PowerShell 7.4 or newer (`pwsh.exe`) and run `cargo fetch --locked` first.
The release script checks the default Windows Cargo cache and its extracted sources offline against `Cargo.lock` before compiling.
The Windows workflow also checks the public crates.io checksums and withdrawal status. To run that check yourself, use
`pwsh -NoProfile -File dev/check-dependencies.ps1 -CheckRegistry`. This sends requests for public package names to crates.io.

The Windows install, setup and release scripts require current Microsoft Defender with real-time protection.
If a check fails, keep the build out of use and inspect Protection History. Passing a scan cannot establish that the program is safe.

**A build of your own** made with `build` takes the next release from here as an update, like any other. Switch that off in
Settings, About, or build it with `dev/setup.ps1`.

## Tests

`bash dev/tests.sh` runs all that are safe to run while you work. They write to temporary folders only.

The ones marked `#[ignore]` are measurements, or need real drives or a real desktop. Never run them all at once. Run one by its name:

    cargo test $A -p meniscus -- --ignored --nocapture small_ones

Scripts in `dev` that press keys or move the mouse wait until nobody has used the PC for a minute (`dev/mine.ps1`).

One test, `cross::tests::it_stands_out_on_anything`, has failed rarely and by chance. If only that one fails, run it again, and tell us.

## Is it faster?

Say so only with numbers: `dev\benchmark.ps1` before and after, on the same PC, and both folders of results. [How](benchmarks/README.md).

## Where things are

| | |
|---|---|
| `crates` | the program. [How it fits together](docs/ARCHITECTURE.md) |
| `dev` | scripts for building, looking and measuring. Each begins with what it does |
| `benchmarks` | how it is measured, and every result |
| `media` | the pictures of the README. `dev/native.ps1` takes them, `dev/media.sh` cuts them, `dev/charts.js` draws the charts |
| `release` | where updates come from, and the public half of the key |

## How it is written

Short names, short sentences in comments that say why, `// SAFETY:` above every `unsafe`. The code is not formatted with `rustfmt`: please do not run it over
files, or nobody can see what you changed. It has to build without a warning.
