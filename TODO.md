# TODO

Work that is known but not done yet, roughly in order of how much it would help. The README's
[limitations](README.md#limitations) list what users should know today.

## Analysis

* **Calling convention.** The architecture registers none. A permissive default (arguments in
  A, BC, DE and HL, every register clobbered) was tried on Super Mario Land 3 and Link's
  Awakening, and is not worth adding before the `push af` and padding items below are fixed
  (the RST dispatchers that were a third blocker are now recognized):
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
  becomes a function only when an analyzed function enables its interrupt. Reading dispatch
  tables found the code that enables Super Mario Land 3's LCD handler; other games may still
  enable interrupts only from code that is never reached.
* **IE restored from a saved copy.** Games save IE in RAM, change it, and later write the saved
  copy back (Super Mario Land 3 at 0x11C1, Link's Awakening at 0x2895). The restored value
  cannot be known, so it counts as enabling all five interrupts, and unused vectors become
  functions again. Following the value through memory would need to know what was saved there.
* **`push af` / `pop af` are not seen as register saves.** AF is not a register: `push af` is
  lifted as a push of A and a push of the flags packed into a byte. Binary Ninja does not see
  that as saving a register, so a function that saves AF appears to take A as an argument.
  Modelling F (or AF) as a register would fix it.
* **Bank switches through helper routines.** Many games switch banks with `ld a, BANK` and a
  call to a routine that writes the bank register, or with a far-call trampoline that reads the
  bank and address from after the call. Those references go to bank 1 today; Mega Man V gets
  almost nothing from banking because of this. The plan is the same as for dispatchers: summarize
  what a routine does from its own MLIL (sets the bank from a register, or calls through a bank
  and address it is given) in the dispatcher activity, and apply the summary at each call in the
  bank switch activity. Survey the helpers of several games before writing the rules. Arguments
  placed after the call are harder: Binary Ninja has no way to say that a call returns a few
  bytes after itself.
* **Dispatch table limits.** Dispatchers and their tables are found (`src/dispatch.rs`), but:
  * A table's length is not recorded anywhere, so entries are read until one is not a ROM
    address, points into the table, or the table reaches the first target after it. A table
    followed by code that none of its entries point to picks up junk entries: Super Mario Land
    3's table at 0x12451A gets a fifth entry 0x0011 from the `ld de, $4000` after it. The range
    of A at the call, when Binary Ninja knows it, would bound some tables.
  * Entries in the switchable region of a table in bank 0 are skipped, as the selected bank is
    not known there; the bank switch activity knows it in many cases. Link's Awakening has many
    such tables.
  * A dispatcher is no longer recognized once a function is made inside it. In Super Mario Land
    2 the junk below makes a function at 0x30, inside the `rst $28` dispatcher, which then ends
    in a tail call to it and stops matching; which code is found then depends on the order of
    analysis (the same ROM gives 1315 or 1305 functions).
* **Jump targets that Binary Ninja resolves are not given a bank.** When Binary Ninja's data
  flow resolves an indirect jump itself, the 16-bit target is used as is, so in banks 2 and up
  it lands in bank 1. In Super Mario Land 2, Binary Ninja decides that the `ret c` at 0x243C9
  returns to a pushed constant 0x43CA rather than to the caller, and decodes bank 1 there; the
  stack must already be off before that point, for a reason not found yet.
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
