# Developing the plugin

## Layout

| Path | What it is |
|---|---|
| `src/arch.rs`, `src/disasm.rs`, `src/lift.rs`, `src/opcodes.rs`, `src/registers.rs` | the `LR35902` architecture |
| `src/view.rs`, `src/cartridge.rs`, `src/hardware.rs` | the "Gameboy ROM" view, the header and bank controllers, the memory map |
| `src/banking.rs`, `src/helpers.rs`, `src/targets.rs`, `src/dispatch.rs`, `src/interrupts.rs` | the analysis passes, one activity each ([analysis.md](analysis.md)) |
| `src/constants.rs` | the constant tracking the passes share |
| `tests/` | integration tests, with their snapshots in `tests/snapshots/` |
| `test/test1/` | the source of the test ROM `tests/fixtures/test1.gb` |
| `tools/corpus.py` | runs the plugin over a folder of ROMs and compares runs |

## Building

`Cargo.toml` pins the `binaryninja` crates to a commit of
[binaryninja-api](https://github.com/Vector35/binaryninja-api), which has to match the Binary
Ninja the plugin runs in. To build for another version, change `rev` for both crates to the
API commit of that version, and `minimumbinaryninjaversion` in `plugin.json` to its build
number.

The build links against the Binary Ninja core library, found through `BINARYNINJADIR` or else
the `lastrun` file Binary Ninja writes when it starts.

```sh
cargo build --release
cargo clippy --release --all-targets   # kept at no warnings, pedantic included
cargo fmt
```

## Testing

```sh
cargo test --release
```

The unit tests need nothing else. The integration tests start a headless Binary Ninja, which
needs a license that allows headless use; each test file shares one Binary Ninja session
through [libtest-mimic](https://github.com/LukasKalbertodt/libtest-mimic) (`tests/common`).
They are [insta](https://insta.rs) snapshot tests of:

* the disassembly and LLIL of every opcode (`opcodes.rs`), flag lifting (`flags.rs`) and
  control flow (`control_flow.rs`);
* small ROMs built in the test, for banking, bank switch helpers, dispatchers, vectors and
  loading (`banking.rs`, `helpers.rs`, `dispatch.rs`, `vectors.rs`, `rom.rs`).

To review a changed snapshot, run `cargo insta review`, or rerun the tests with
`INSTA_UPDATE=always` and read the diff in git.

A change to analysis is easiest to review as two commits: first a test that shows what the
plugin does today, then the change with the snapshot diff it causes.

The test ROM `tests/fixtures/test1.gb` is built from `test/test1` with
[GBDK-2020](https://github.com/gbdk-2020/gbdk-2020) (`make` in that directory).

## Checking against real ROMs

`tools/corpus.py` loads each ROM of a folder in a headless Binary Ninja with only the given
build of the plugin, and writes one JSON line per ROM: the view that opened it, the analysis
time, the number of functions and of functions that do not return, dispatchers and their
tables, table targets that look like junk, and the bank switch helpers found and far calls
followed. ROMs are not part of the repository.

```sh
export BN_INSTALL_DIR=~/binaryninja   # the folder that holds python/binaryninja
cargo build --release
cp target/release/libgameboy.so before.so
tools/corpus.py run path/to/roms before.jsonl --plugin before.so
# ...change the plugin, cargo build --release...
tools/corpus.py run path/to/roms after.jsonl
tools/corpus.py compare before.jsonl after.jsonl
tools/corpus.py summary after.jsonl
```

`compare` lists the ROMs that gained or lost functions, and the totals. Keep in mind:

* About 3% of ROMs give a slightly different result from run to run of the same build (see
  `TODO.md`). Before reading a loss as a regression, run that ROM a few times with each build
  (`--match NAME --jobs 1`).
* Nothing else that uses Binary Ninja, such as `cargo test`, should run at the same time: the
  load makes ROMs time out, and they show up as errors.

## Releasing

Update the version in `Cargo.toml` and `plugin.json`, move the "Unreleased" entries of
`CHANGELOG` under the new version, and tag the commit. A native plugin is built for one Binary
Ninja version; say which in the release notes.
