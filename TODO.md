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
  if nothing refers to it in the end (the test ROM and Link's Awakening both have one). Over
  the ROM set, 556 of 1597 ROMs have a function at 0x38, 180 of them with `0xFF` there itself
  (an unused vector, where `rst $38` would call itself forever); each of those also has an
  `rst $38` outside a run of `0xFF`, from data decoded as code elsewhere. 489 functions in 198
  ROMs consist of `0xFF` bytes only. Options: no function at 0x38 when the byte there is
  `0xFF`, since nothing real can run there; or treat a run of `0xFF` as not code.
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
  that as saving a register, so a function that saves AF appears to take A as an argument (7 of
  the 12 functions in Link's Awakening that start with `push af`). Tried and dropped: AF as a
  register pair of A and a synthetic F, which only `push af` writes (from the flags) and only
  `pop af` reads (setting the flags from it). The A parameters went away (7 to 0), but:
  * the push still was not a register save, since F is written just before it, so the
    decompiler showed the flag packing, a copy of AF to a local, and a copy back at the end;
  * with AF live across the function, Binary Ninja named every use of A `AF:1.b` (as it does
    D in `DE:1.b`), so `char A_3 = data_c19f & 0x7f` became `AF:1.b = data_c19f; AF:1.b &= 0x7f`.
  Pushing an F that is not synced with the flags would avoid the first, but loses the flags
  that `pop af` restores.
* **Bank switches through helper routines.** Done for the two common kinds (`src/helpers.rs`):
  routines that select the bank given in a register, and far-call routines given the bank and
  target in registers, such as Pokémon's `Bankswitch`. Over the 1612-ROM set, functions rose from
  308,495 to 337,551 (Pokémon Red 337 to 457, Mega Man IV 245 to 513, Link's Awakening 458 to
  920), and 47 ROMs lost functions that were found from bank 1 code called in the wrong bank
  (Marble Madness 143 to 34, checked). Not followed yet:
  * Calls through a table, such as Pokémon's `Predef` (an index in A).
  * Arguments placed after the call, or read through the stack pointer (Donkey Kong Land 2);
    Binary Ninja has no way to say that a call returns a few bytes after itself.
  * Helpers that switch, copy data and switch back (Metroid II, Kirby's Dream Land): these would
    add data references only.
  * Far calls to a constant bank, such as Wario Blast's 0x3BF0, which selects bank 7 and calls
    HL: the summary has no way to say the bank is a constant.
  * Helpers that switch, copy data and switch back are not summarized, which is right for data
    but leaves Harvest Moon's 0x3F7F (bank in D) as an unknown bank switch.
  * Helpers in Final Fantasy Adventure and Final Fantasy Legend II, whose function counts did
    not change; not looked at yet.
* **Code copied to RAM.** Final Fantasy Legend (23 functions) runs much of its code from RAM:
  its RST vectors jump to 0xD3E3 and the like, and routines end in `jp 0xC384`. The code is
  copied from ROM at startup, so finding copy loops with known source and destination, and
  showing the ROM bytes at their RAM address, would let analysis follow it. Every game copies
  at least its OAM DMA routine to HRAM this way.
* **Code addresses kept in RAM.** Wario Blast's main loop ends in `jp hl` with HL loaded from
  0xC161, where each state stores the address of the next one. The constants stored to such a
  variable would give the targets.
* **Dispatch table limits.** Dispatchers and their tables are found (`src/dispatch.rs`), but:
  * A table's length is not recorded anywhere, so entries are read until one is not a ROM
    address, points into the table, or the table reaches the first target after it. A table
    followed by code that none of its entries point to picks up junk entries: Super Mario Land
    3's table at 0x12451A gets a fifth entry 0x0011 from the `ld de, $4000` after it. The range
    of A at the call, when Binary Ninja knows it, would bound some tables.
  * Entries in the switchable region of a table in bank 0 are skipped, as the selected bank is
    not known there. Over the 352 ROMs with dispatchers, 2649 of 49,684 entries are skipped (119
    ROMs), but the bank switch activity knows the bank at only 109 of the 2849 dispatch calls
    in bank 0, which would resolve 245 of them (24 ROMs, such as Donkey Kong). Link's
    Awakening's largest table (0x3952, 125 entries) gives each entry its own bank, read from a
    table at 0x4000 indexed by the same value.
* **The bank on entry to a function** could come from its callers: code in bank N calls with
  bank N selected, and the bank switch activity knows the bank at some calls from bank 0. It
  would take analysis across functions, for little: of 203,286 functions in bank 0 over the
  ROM set, the known callers of only 9,960 agree on one bank other than bank 1, and those
  functions have 837 references into the switchable region (191 ROMs) and 187 skipped table
  entries. Most functions in bank 0 have a caller whose bank is not known (129,999) or no
  caller that analysis sees (43,045).
* **Results vary a little between runs.** Analysis order changes what is found in about 3% of
  ROMs: two runs of the same build over 1612 ROMs differed in the function count of 51, by up
  to a few dozen functions, and Super Mario Land 2 (Rev 2) gives 1305 or 1308. Heisei Tensai
  Bakabon (Japan) varies the most: 281, 284 or 310 functions over runs of the same build. There
  the `rst $00` dispatcher at 0x0 is not recognized, because it is split into functions at 0x4,
  0x6, 0x7 and the `rst $08` vector at 0x8, so no one function holds the whole data flow from
  the return address to `jp hl`. The tables after `rst $00` are then decoded as code, and
  entries such as 0x03DF decode as `rst $18`, which makes a function at 0x18 in the middle of
  the routine at 0x10. Its pieces tail-call each other in a cycle (0x16 and 0x18), and whether
  that cycle returns depends on which piece is analyzed first; 29 functions past calls to 0x10
  depend on it. Recognizing a dispatcher across the tail calls that splits leave, or not making
  functions of vectors inside other code, would remove this case. Where it comes
  from is not known yet; `tools/corpus.py compare` shows it as noise between runs.
* **Calling conventions of compiled code.** Code built with GBDK or SDCC follows real
  conventions: an older stack-based one and the register-based `sdcccall(1)`. These could be
  added as conventions to pick per function or per view, starting from the SDCC documentation
  and tested on `tests/fixtures/test1.gb`, which GBDK built.

## Coverage

* **More bank controllers.** Counts are from a set of 1612 original Game Boy ROMs, which has no
  Game Boy Color games.
  * What writing 0 to the ROM bank register does on HuC1 and MBC7 is not documented in Pan Docs;
    it is taken to select bank 0.
  * Hard, as they do not fit a fixed bank 0 and one switchable 16 KiB bank, so the view would
    have to change: MBC1 multicarts and mode 1 (6 ROMs, such as Mortal Kombat & Mortal Kombat
    II), MMM01 (none), MBC6 (none) and TAMA5, which selects banks through indexed registers
    (1). Sachen's unlicensed carts (6) claim MBC1 with an invalid ROM size and use their own
    mappers.
* **Game Boy Color VRAM and WRAM banks** are mapped as flat memory. This barely affects
  analysis.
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
