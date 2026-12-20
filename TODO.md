# TODO

Work that is known but not done yet, roughly in order of how much it would help. The README's
[limitations](README.md#limitations) list what users should know today.

## Analysis

* **Calling convention.** The architecture registers none. A permissive default (arguments in
  A, BC, DE and HL, every register clobbered) was tried on Super Mario Land 3 and Link's
  Awakening, and is not worth adding before the RST, `push af` and padding items below are
  fixed:
  * Binary Ninja already uses each function's own clobbered registers at its call sites, so
    the convention's clobber list barely matters; values after calls were right in every
    variant tried.
  * Parameters got worse: functions whose stack is off after an RST dispatcher, junk functions
    at unused vectors (since fixed: only vectors in use are functions now), and functions
    starting with `push af` all came out taking all four registers, and Binary Ninja stopped
    showing register saves (`__saved_*`).
  * With A as the return register, every function returns whatever A last held, for example
    the bank it restored before `ret`; without one, real results in A are lost.
* **`rst $38` from padding.** Unused ROM is usually filled with `0xFF`, which decodes as
  `rst $38`, so analysis that strays into padding at any point leaves a function at 0x38, even
  if nothing refers to it in the end (the test ROM and Link's Awakening both have one).
* **Interrupt handlers enabled from code that analysis does not reach.** An interrupt vector
  becomes a function only when an analyzed function enables its interrupt. Super Mario Land 3
  enables the LCD interrupt (`ld hl, $ffff; set 1, (hl)`) only in bank 1 code that no analyzed
  code calls directly, so its LCD handler at 0x48 is not a function. Better coverage of banked
  code, for example through the RST jump tables below, would find it.
* **`push af` / `pop af` are not seen as register saves.** AF is not a register: `push af` is
  lifted as a push of A and a push of the flags packed into a byte. Binary Ninja does not see
  that as saving a register, so a function that saves AF appears to take A as an argument.
  Modelling F (or AF) as a register would fix it.
* **Bank switches through helper routines.** Many games switch banks with `ld a, BANK` and a
  call to a routine that writes the bank register, or with a far-call trampoline that reads the
  bank and address from after the call. Those references go to bank 1 today; Mega Man V gets
  almost nothing from banking because of this. One approach: recognize a function that writes A
  to the bank register, and treat a call to it as a bank write of A. The patterns differ
  between games.
* **RST jump tables.** Games often dispatch with `rst $00` or `rst $28` through a table of
  addresses right after the instruction. It is lifted as a plain call, so the table is
  disassembled as code and its targets are never found. Worse, table entries that decode as
  `pop` give the dispatcher's caller a wrong stack adjustment, which throws off every push and
  pop after the call (for example Super Mario Land 3's LCD handler at 0x1D3). Recognizing the
  dispatcher is pattern-based.
* **Calling conventions of compiled code.** Code built with GBDK or SDCC follows real
  conventions: an older stack-based one and the register-based `sdcccall(1)`. These could be
  added as conventions to pick per function or per view, starting from the SDCC documentation
  and tested on `tests/fixtures/test1.gb`, which GBDK built.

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
