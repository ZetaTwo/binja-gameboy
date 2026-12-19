# TODO

Work that is known but not done yet, roughly in order of how much it would help. The README's
[limitations](README.md#limitations) list what users should know today.

## Analysis

* **Calling convention.** The architecture registers none, so the decompiler shows arguments
  such as `arg1.B` and cannot tell which registers a call uses or clobbers. Game Boy code has no
  standard ABI, so the best default is a permissive one: arguments in A, BC, DE and HL, the
  result in A or HL, and every register clobbered. A wrong convention misleads the decompiler
  (hidden arguments, or registers treated as preserved), so it needs checking on real games.
* **Bank switches through helper routines.** Many games switch banks with `ld a, BANK` and a
  call to a routine that writes the bank register, or with a far-call trampoline that reads the
  bank and address from after the call. Those references go to bank 1 today; Mega Man V gets
  almost nothing from banking because of this. One approach: recognize a function that writes A
  to the bank register, and treat a call to it as a bank write of A. The patterns differ
  between games.
* **RST jump tables.** Games often dispatch with `rst $00` or `rst $28` through a table of
  addresses right after the instruction. It is lifted as a plain call, so the table is
  disassembled as code and its targets are never found. Recognizing the dispatcher is
  pattern-based.

## Coverage

* **More bank controllers.** MBC1's upper bank bits (banks 0x20 and above on 1 MiB cartridges),
  and the MMM01, MBC6, MBC7, HuC1 and HuC3 controllers, are not modelled.
* **Game Boy Color VRAM and WRAM banks** are mapped as flat memory. This barely affects
  analysis.
* **Raw views.** The bank switch activity only runs for the "Gameboy ROM" view. In a raw binary
  analyzed with the `LR35902` architecture, calls and conditional jumps from bank 0 into the
  switchable region get no target.
* EI's one-instruction delay and the HALT bug are left out on purpose: neither matters for
  static analysis.

## Verification

* **Check the flags by running code.** Flag semantics are checked against Pan Docs and
  gbz80(7), and recorded in the snapshot tests, but nothing executes them. Running Blargg's
  `cpu_instrs` through an emulator, or comparing the lifted code against one, would prove them.
* **macOS and Windows builds** have not been tried. CI for them needs the Binary Ninja core
  library to link against.

## Release

* Merge the Rust port into `master`.
* Cut a release. `plugin.json` already says 1.3, and the
  [sample plugin's](https://github.com/Vector35/sample_plugin) release workflow bumps the version
  itself: either run the workflow from 1.2, or tag 1.3 by hand.
* Ask for a view-only listing in the extension manager with an issue on
  [Vector35/community-plugins](https://github.com/Vector35/community-plugins).
