# Gameboy Binary Ninja plugin

## Description

A native Binary Ninja plugin, written in Rust, that loads Game Boy ROMs and disassembles and
lifts Game Boy CPU code (Sharp LR35902 / SM83).

Based on [bnGB](https://github.com/icecr4ck/bnGB) by [Hugo Porcher (icecr4ck)](https://github.com/icecr4ck).
Extended by [Carl Svensson (ZetaTwo)](https://github.com/ZetaTwo) and [Sam Russell (samrussell)](https://github.com/samrussell).

For a list of changes, read the [changelog](CHANGELOG).
Known work that is not done yet is listed in [TODO.md](TODO.md).

### Features

* The `LR35902` architecture: disassembly and lifting of every instruction to LLIL, with flags
  as Pan Docs and gbz80(7) describe them
* The "Gameboy ROM" view: every ROM bank mapped (bank N at `N << 16 | 0x4000`), IO register
  and vector symbols, flag enums for IO registers, and a typed cartridge header
* Bank switches followed for most bank controllers, including through helper routines like
  Pokémon's `Bankswitch`
* Dispatch tables after `rst`/`call` recognized, typed and followed
* Interrupt handlers found from writes to IE

How each part works, and what it does not handle, is described in
[docs/analysis.md](docs/analysis.md). Each analysis pass can be turned off in Settings, or for
one file with "Open with Options" (`analysis.gameboy.*`). For a ROM without the Nintendo logo,
such as an unlicensed cartridge, pick the "Gameboy ROM" view with "Open with Options".

## Installation

Native plugins are built for one Binary Ninja version: `Cargo.toml` pins the API commit (see
[docs/development.md](docs/development.md) to change it). Build, then copy the library into
your user plugin directory and restart Binary Ninja:

```sh
cargo build --release
```

| Platform | Library                           | Plugin directory                                   |
|----------|-----------------------------------|----------------------------------------------------|
| Linux    | `target/release/libgameboy.so`    | `~/.binaryninja/plugins/`                          |
| macOS    | `target/release/libgameboy.dylib` | `~/Library/Application Support/Binary Ninja/plugins/` |
| Windows  | `target\release\gameboy.dll`      | `%APPDATA%\Binary Ninja\plugins\`                  |

## Development

Building, tests and the tool that checks the plugin against a folder of real ROMs are
described in [docs/development.md](docs/development.md).

## References

* [Pan Docs](https://gbdev.io/pandocs/)
* [gbz80(7)](https://rgbds.gbdev.io/docs/gbz80.7), the RGBDS instruction reference
* [Game Boy opcode table](https://gbdev.io/gb-opcodes/optables/)
* [Gekkio's Game Boy Complete Technical Reference](https://gekkio.fi/files/gb-docs/gbctr.pdf)
* [Gameboy Project](https://github.com/ZetaTwo/gameboy-project)

## License

This plugin is released under a [MIT](LICENSE) license.
