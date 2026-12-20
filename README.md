# Gameboy Binary Ninja plugin

## Description

A native Binary Ninja plugin, written in Rust, that loads Game Boy ROMs and disassembles and
lifts Game Boy CPU code (Sharp LR35902 / SM83).

Based on [bnGB](https://github.com/icecr4ck/bnGB) by [Hugo Porcher (icecr4ck)](https://github.com/icecr4ck).
Extended by [Carl Svensson (ZetaTwo)](https://github.com/ZetaTwo) and Sam Russell.

For a list of changes, read the [changelog](CHANGELOG).
Known work that is not done yet is listed in [TODO.md](TODO.md).

### Features

* The `LR35902` architecture: disassembly, branch information and lifting of every instruction
  to LLIL, with flags computed as described by Pan Docs and gbz80(7)
* The "Gameboy ROM" view, which recognizes ROMs by the logo in the cartridge header; for a ROM
  without the logo, such as an unlicensed cartridge, pick it with "Open with Options"
* IO register, interrupt handler and entry point symbols
* Functions at the RST and interrupt vectors that are in use: an RST vector when code calls it
  with `rst`, an interrupt vector when code enables the interrupt in IE (all five when IE is
  written with a value that cannot be known)
* Dispatch tables: a routine that jumps through a table of addresses placed right after the
  call to it (as `rst $28` does in many games) is recognized from its data flow; calls to it do
  not fall through into the table, the table is typed as an array of code pointers, and its
  targets become functions
* Flag enums, named as in [hardware.inc](https://github.com/gbdev/hardware.inc), for the IO
  registers whose bits are independent flags (LCDC, STAT, IE, IF, SC, NR52 and KEY1), so the
  decompiler shows for example `LCDC = LCDC_ENABLE | LCDC_BG`
* A `cartridge_header` type on the header at `0x104`, and a log message when the header or
  global checksum does not match the ROM
* ROM banking:
  * every bank in the file is mapped; banks 0 and 1 are at their CPU addresses (`0x0000` and
    `0x4000`) and bank N (N ≥ 2) at `N << 16 | 0x4000`, in sections `ROM0` and `ROMX_NN`
  * code in a bank refers to the switchable region (`0x4000-0x7FFF`) of its own bank
  * code in bank 0 or RAM refers to bank 1, unless it selected another bank by writing a
    constant to the bank controller first (MBC1, MBC2, MBC3, MBC5, MBC7, HuC1, HuC3 and the
    Game Boy Camera's, read from the header)
  * bank switch helpers are recognized from their data flow and followed at calls with known
    arguments: a routine that selects the bank given in a register (like `ld (0x2000), a;
    ret`), and a far call that calls an address in a bank given in registers (like Pokémon's
    `Bankswitch`, bank in B and address in HL). A call to a far call helper is shown as a call
    to the routine it reaches, with a "Far call" tag naming the helper
  * in a raw view with the `LR35902` architecture, or with bank switch resolution turned off,
    such references go to bank 1

The analysis passes can each be turned off in Settings, or for one file with "Open with
Options": `analysis.gameboy.resolveBankSwitches`, `analysis.gameboy.findBankHelpers`,
`analysis.gameboy.findDispatchers` and `analysis.gameboy.findInterruptHandlers`.

### Limitations

* Bank switch helpers that take their arguments from a table (like Pokémon's `Predef`) or from
  the bytes after the call are not followed; such references go to bank 1
* MBC1 multicarts (told by the logo of a second game in bank 0x10), and the MMM01, MBC6 and
  TAMA5 controllers, are not modelled; MBC1 mode 1, which maps other banks at 0x0000, is not
  either
* EI's one-instruction delay and the HALT bug are not modelled

## Building

Native plugins are built against a specific version of the Binary Ninja API. `Cargo.toml` pins
the `binaryninja` crates to a commit of
[binaryninja-api](https://github.com/Vector35/binaryninja-api); it has to match the Binary Ninja
you run the plugin in. To build for another version, change `rev` for both crates in
`Cargo.toml` to the API commit of that version.

The build links against the Binary Ninja core library. It finds Binary Ninja through the
`BINARYNINJADIR` environment variable, or else through the `lastrun` file that Binary Ninja writes
when it starts.

```sh
cargo build --release
```

## Installation

Copy the built library into your Binary Ninja user plugin directory and restart Binary Ninja:

| Platform | Library                           | Plugin directory                                   |
|----------|-----------------------------------|----------------------------------------------------|
| Linux    | `target/release/libgameboy.so`    | `~/.binaryninja/plugins/`                          |
| macOS    | `target/release/libgameboy.dylib` | `~/Library/Application Support/Binary Ninja/plugins/` |
| Windows  | `target\release\gameboy.dll`      | `%APPDATA%\Binary Ninja\plugins\`                  |

## Testing

```sh
cargo test --release
```

The unit tests need nothing else. The integration tests in `tests/` start a headless Binary
Ninja, which needs a license that allows headless use. They are [insta](https://insta.rs)
snapshot tests of the disassembly and LLIL of every opcode, of flag lifting, of control flow,
of banking, and of a whole test ROM. To review a changed snapshot, run
`cargo insta review`, or rerun the tests with `INSTA_UPDATE=always` and read the diff.

The test ROM `tests/fixtures/test1.gb` is built from `test/test1` with
[GBDK-2020](https://github.com/gbdk-2020/gbdk-2020) (`make` in that directory).

`tools/corpus.py` checks the plugin against a folder of real ROMs, which are not part of the
repository: it loads each one in a headless Binary Ninja with only the release build of this
plugin, records what analysis found (functions, dispatchers and their tables, and table targets
that look like junk) as one JSON line per ROM, and compares two runs:

```sh
export BN_INSTALL_DIR=~/binaryninja   # the folder that holds python/binaryninja
cargo build --release
tools/corpus.py run path/to/roms before.jsonl
# ...change the plugin, cargo build --release...
tools/corpus.py run path/to/roms after.jsonl
tools/corpus.py compare before.jsonl after.jsonl
```

## References

* [Pan Docs](https://gbdev.io/pandocs/)
* [gbz80(7)](https://rgbds.gbdev.io/docs/gbz80.7), the RGBDS instruction reference
* [Game Boy opcode table](https://gbdev.io/gb-opcodes/optables/)
* [Gekkio's Game Boy Complete Technical Reference](https://gekkio.fi/files/gb-docs/gbctr.pdf)
* [Gameboy Project](https://github.com/ZetaTwo/gameboy-project)

## License

This plugin is released under a [MIT](LICENSE) license.
