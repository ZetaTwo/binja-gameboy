# How the plugin analyzes a ROM

The plugin has three parts: the `LR35902` architecture, which decodes and lifts single
instructions; the "Gameboy ROM" view, which maps the cartridge; and analysis passes, which
look at whole functions to find what one instruction cannot know. This page describes each,
and what it does not handle.

## Architecture (`LR35902`)

* Disassembly, branch information and LLIL for every opcode, including the CB-prefixed ones.
* The registers are A, the pairs BC, DE and HL with their halves, SP and PC. The flags Z, N,
  H and C are LLIL flags, set as Pan Docs and gbz80(7) describe, so conditions read them
  directly.
* AF is not a register. `push af` pushes A and then a byte made from the flags; `pop af` sets
  the flags from the byte it pops, then A. Binary Ninja therefore does not see `push af` ...
  `pop af` as saving a register, and a function that starts with `push af` looks as if it
  takes A as an argument. Modelling AF as a pair of A and a synthetic F register was tried and
  dropped: it removed those arguments, but made the decompiler show every use of A as
  `AF:1.b` (see `TODO.md`).
* `di`, `ei`, `halt` and `stop` are intrinsics. EI's one-instruction delay and the HALT bug are
  not modelled.
* The address size is 2 bytes, the CPU's; addresses of banks 2 and above are wider (see below),
  and the lifter writes those as 4-byte pointers.
* There is no calling convention: code on the Game Boy rarely follows one.

## View ("Gameboy ROM")

* Offered for files with the Nintendo logo in the cartridge header at `0x104`. For a ROM
  without it, such as an unlicensed cartridge, pick the view with "Open with Options".
* Every bank in the file is mapped. Banks 0 and 1 are at their CPU addresses, `0x0000` and
  `0x4000`; bank N (N ≥ 2) is at `N << 16 | 0x4000`, so `0x24010` is `0x4010` in bank 2.
  The sections are `ROM0`, `ROMX_01`, `ROMX_02` and so on. RAM and the IO registers are mapped
  at their CPU addresses.
* Symbols for the IO registers, the RST and interrupt vectors and the entry point, and flag
  enums named as in [hardware.inc](https://github.com/gbdev/hardware.inc) for the IO registers
  whose bits are independent flags (LCDC, STAT, IE, IF, SC, NR52 and KEY1).
* A `cartridge_header` type at `0x104`, and a log message when the header or global checksum
  does not match.
* An address in the switchable region (`0x4000-0x7FFF`) used by code in a bank is resolved to
  that bank. Code in bank 0 or RAM refers to bank 1, unless an analysis pass below knows
  better.

A raw view with the `LR35902` architecture maps the file flat and resolves no bank switches:
switching banks is a property of the cartridge, not of the CPU.

## Analysis passes

Each pass is an activity in Binary Ninja's function analysis workflow, in its own module. All
but one have a setting, on by default, that turns it off in Settings or, for one file, in
"Open with Options".

| Activity and setting | Runs in | Module |
|---|---|---|
| `analysis.gameboy.resolveBankSwitches` | Gameboy ROM view | `src/banking.rs` |
| `analysis.gameboy.findBankHelpers` | Gameboy ROM view | `src/helpers.rs` |
| `analysis.gameboy.addSwitchableTargets` (always on) | any `LR35902` view | `src/targets.rs` |
| `analysis.gameboy.findDispatchers` | any `LR35902` view | `src/dispatch.rs` |
| `analysis.gameboy.findInterruptHandlers` | Gameboy ROM view | `src/interrupts.rs` |

### Bank switches (`resolveBankSwitches`)

Follows writes of known values to the bank controller in functions in bank 0 and RAM. After a
write selects a bank, calls, jumps and loads into the switchable region are pointed at that
bank in the lifted IL. The disassembly still shows the CPU address; LLIL and everything above
show the bank address.

The controller comes from the cartridge type in the header: MBC1 (with the upper bank bits on
cartridges of 1 MiB and more), MBC2, MBC3, MBC5, MBC7, HuC1, HuC3 and the Game Boy Camera's.
MBC1 multicarts, which are told by the logo of a second game in bank 0x10, MMM01, MBC6 and
TAMA5 are not modelled.

Code in the switchable region that selects another bank switches itself out, so functions there
are not followed, except for far calls (below).

### Bank switch helpers (`findBankHelpers`)

Many games switch banks by calling a routine. This pass summarizes routines in bank 0 and RAM
from the flow of values through them, and stores the summary in function metadata:

| Metadata key | Meaning | Example |
|---|---|---|
| `gameboy.selects_bank` | returns with the bank given in this register selected | `ld (0x2000), a; ret` |
| `gameboy.far_call` | calls `target` in `bank`, each a register or a constant (a bank number, an address) | Pokémon's `Bankswitch`: bank in B, target in HL; Wario Blast's: bank 7, target in HL |
| `gameboy.calls_through` | jumps to the address given in this register | `jp hl` |

Summaries compose: a routine that calls a recognized helper is summarized through it, so a
routine that calls a selector and then jumps through HL is a far call. A call forgets only the
registers that Binary Ninja reports the callee clobbers. When a summary changes, the callers
are analyzed again.

The bank switch pass applies the summaries at calls with known arguments: after a call to a
selector, the bank is known; a call to a far call helper is rewritten as a call to the routine
it reaches, in any bank, and gets a "Far call" tag naming the helper.

Not followed: helpers that take arguments from a table (Pokémon's `Predef`) or from the bytes
after the call, and helpers that switch, copy data and switch back.

### Switchable targets (always on)

The architecture reports no branch target for calls and jumps from bank 0 or RAM into the
switchable region, because one instruction cannot know which bank is selected, and a guessed
bank 1 target would leave a stray function behind. This pass runs after the bank switch pass
and makes functions of the targets as the lifted IL ends up with them: the bank that was
resolved, or bank 1 when nothing was (in raw views, or with the bank switch pass off).

### Dispatchers (`findDispatchers`)

Games branch on a value with a routine that pops its return address, reads the entry selected
by A from the table of addresses after the call, and jumps there, often through `rst $00` or
`rst $28`. The pass recognizes these routines from Binary Ninja's data flow (they never return,
and jump to values read at addresses computed from the return address), marks them as not
returning and with the `gameboy.dispatcher` metadata key, reads the table after each call to
them, types it as an array of code pointers and makes functions of its targets.

A table's length is not recorded anywhere, so entries are read until one is not a ROM address,
points back into the table, or the table reaches the first target after it. Entries in the
switchable region of a table in bank 0 are skipped, since the selected bank is not known there.

### Interrupt handlers (`findInterruptHandlers`)

Interrupt vectors are called by the hardware, not by code, and only for interrupts enabled in
IE. A vector becomes a function when code writes IE with its bit set; a write whose value is
not known enables all five. RST vectors become functions when code calls them with `rst`.
