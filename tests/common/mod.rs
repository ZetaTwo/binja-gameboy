#![allow(
    dead_code,
    reason = "each test binary uses a different subset of these helpers"
)]

//! Shared setup for the headless integration tests.
//!
//! The Rust API cannot render LLIL as text, so the helpers here call the core directly, the
//! same way the Python API's `str()` on an LLIL instruction does.

use std::ffi::CStr;
use std::ptr;

use binaryninja::headless::{InitializationOptions, Session};
use binaryninjacore_sys as sys;
use libtest_mimic::{Arguments, Trial};

pub const ARCH_NAME: &str = "LR35902";

/// Runs `tests` with the usual test command line and output, in one headless session with
/// only bundled plugins and this plugin registered, and exits with the result.
///
/// The test targets do not use the default harness: it has no setup or teardown, and the core
/// must be initialized exactly once per process and shut down at the end. Initializing it again
/// while another test analyzes a ROM leaves that ROM's functions without IL, and it cannot start
/// again once it has shut down.
pub fn run(tests: &[(&'static str, fn())]) -> ! {
    let args = Arguments::from_args();
    let trials = tests
        .iter()
        .map(|&(name, test)| {
            Trial::test(name, move || {
                test();
                Ok(())
            })
        })
        .collect();
    if args.list {
        libtest_mimic::run(&args, trials).exit();
    }
    let options = InitializationOptions::default()
        .with_user_plugins(false)
        .with_repo_plugins(false);
    let session = Session::new_with_opts(options).expect("failed to start a headless session");
    gameboy::register();
    let conclusion = libtest_mimic::run(&args, trials);
    drop(session);
    conclusion.exit()
}

fn architecture() -> *mut sys::BNArchitecture {
    // SAFETY: the name is a valid C string; architectures live for the whole process.
    let arch = unsafe { sys::BNGetArchitectureByName(c"LR35902".as_ptr()) };
    assert!(!arch.is_null(), "{ARCH_NAME} is not registered");
    arch
}

/// Renders instruction `index` of `il` as text.
///
/// # Safety
///
/// `il` must be a valid LLIL function and `func` null or a valid function.
unsafe fn instruction_text(
    il: *mut sys::BNLowLevelILFunction,
    func: *mut sys::BNFunction,
    arch: *mut sys::BNArchitecture,
    index: usize,
) -> String {
    let mut tokens = ptr::null_mut();
    let mut count = 0;
    // SAFETY: the caller guarantees `il` and `func`; null settings selects the defaults.
    let ok = unsafe {
        sys::BNGetLowLevelILInstructionText(
            il,
            func,
            arch,
            index,
            ptr::null_mut(),
            &raw mut tokens,
            &raw mut count,
        )
    };
    // SAFETY: on success the core returned `count` tokens.
    if ok {
        unsafe { take_tokens(tokens, count) }
    } else {
        "<no text>".into()
    }
}

/// Joins the text of `count` instruction tokens, and frees them.
///
/// # Safety
///
/// `tokens` must be `count` tokens returned by the core, each with a valid C string, not yet
/// freed.
unsafe fn take_tokens(tokens: *mut sys::BNInstructionTextToken, count: usize) -> String {
    // SAFETY: guaranteed by the caller; the tokens are freed exactly once, after the last read.
    unsafe {
        let text = std::slice::from_raw_parts(tokens, count)
            .iter()
            .map(|token| CStr::from_ptr(token.text).to_string_lossy())
            .collect();
        sys::BNFreeInstructionText(tokens, count);
        text
    }
}

/// Every instruction of `il` as text.
///
/// # Safety
///
/// As for [`instruction_text`].
unsafe fn il_lines(
    il: *mut sys::BNLowLevelILFunction,
    func: *mut sys::BNFunction,
    arch: *mut sys::BNArchitecture,
) -> Vec<String> {
    // SAFETY: forwarded from the caller.
    let count = unsafe { sys::BNGetLowLevelILInstructionCount(il) };
    // SAFETY: forwarded from the caller; every index is below the count.
    (0..count)
        .map(|i| unsafe { instruction_text(il, func, arch, i) })
        .collect()
}

/// Lifts one instruction at `addr` into a fresh LLIL function, as analysis does for each
/// instruction. Returns the lifted length, or `None` if lifting failed, and the IL as text.
pub fn lift(data: &[u8], addr: u64) -> (Option<usize>, Vec<String>) {
    let arch = architecture();
    // SAFETY: `arch` is valid; a null function creates an unbacked LLIL function, which is
    // freed below after its last use.
    unsafe {
        let il = sys::BNCreateLowLevelILFunction(arch, ptr::null_mut());
        sys::BNLowLevelILSetCurrentAddress(il, arch, addr);
        let mut len = data.len();
        let lifted = sys::BNGetInstructionLowLevelIL(arch, data.as_ptr(), addr, &raw mut len, il);
        let lines = il_lines(il, ptr::null_mut(), arch);
        sys::BNFreeLowLevelILFunction(il);
        (lifted.then_some(len), lines)
    }
}

/// The analyzed LLIL of every function in `view`, ordered by start address.
pub fn function_llil(view: &binaryninja::binary_view::BinaryView) -> Vec<(u64, Vec<String>)> {
    let mut functions = Vec::new();
    // SAFETY: `view.handle` is valid for the lifetime of `view`. The function list and each
    // function's LLIL are new references released below.
    unsafe {
        let mut count = 0;
        let list = sys::BNGetAnalysisFunctionList(view.handle, &raw mut count);
        for &func in std::slice::from_raw_parts(list, count) {
            let il = sys::BNGetFunctionLowLevelIL(func);
            let lines = if il.is_null() {
                vec!["<no LLIL>".into()]
            } else {
                let lines = il_lines(il, func, sys::BNGetFunctionArchitecture(func));
                sys::BNFreeLowLevelILFunction(il);
                lines
            };
            functions.push((sys::BNGetFunctionStart(func), lines));
        }
        sys::BNFreeFunctionList(list, count);
    }
    functions.sort_by_key(|(start, _)| *start);
    functions
}

/// The analyzed MLIL of every function in `view`, ordered by start address.
pub fn function_mlil(view: &binaryninja::binary_view::BinaryView) -> Vec<(u64, Vec<String>)> {
    let mut functions = Vec::new();
    // SAFETY: as in `function_llil`; each MLIL function is released after its last use, and
    // every instruction index is below its count.
    unsafe {
        let mut count = 0;
        let list = sys::BNGetAnalysisFunctionList(view.handle, &raw mut count);
        for &func in std::slice::from_raw_parts(list, count) {
            let il = sys::BNGetFunctionMediumLevelIL(func);
            let lines = if il.is_null() {
                vec!["<no MLIL>".into()]
            } else {
                let arch = sys::BNGetFunctionArchitecture(func);
                let lines = (0..sys::BNGetMediumLevelILInstructionCount(il))
                    .map(|i| {
                        let mut tokens = ptr::null_mut();
                        let mut count = 0;
                        let ok = sys::BNGetMediumLevelILInstructionText(
                            il,
                            func,
                            arch,
                            i,
                            &raw mut tokens,
                            &raw mut count,
                            ptr::null_mut(),
                        );
                        if ok {
                            take_tokens(tokens, count)
                        } else {
                            "<no text>".into()
                        }
                    })
                    .collect();
                sys::BNFreeMediumLevelILFunction(il);
                lines
            };
            functions.push((sys::BNGetFunctionStart(func), lines));
        }
        sys::BNFreeFunctionList(list, count);
    }
    functions.sort_by_key(|(start, _)| *start);
    functions
}

/// An empty ROM of `size` bytes with the header logo the view recognizes ROMs by.
pub fn rom_with_header(size: usize) -> Vec<u8> {
    let fixture = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/test1.gb"
    ))
    .expect("failed to read the test ROM");
    let mut rom = vec![0; size];
    rom[0x104..0x134].copy_from_slice(&fixture[0x104..0x134]);
    rom
}

/// Writes `rom` to the test's temporary directory and loads it with analysis.
pub fn load_rom(
    name: &str,
    rom: &[u8],
) -> binaryninja::rc::Ref<binaryninja::binary_view::BinaryView> {
    let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, rom).expect("failed to write the ROM");
    binaryninja::load(&path).expect("failed to load the ROM")
}

/// Where [`analyze_cases`] puts the code that calls every case.
const MAIN: usize = 0x150;
/// Where [`analyze_cases`] puts the first case; the rest follow every [`CASE_STRIDE`] bytes.
const FIRST_CASE: usize = 0x200;
const CASE_STRIDE: usize = 0x20;

fn case_addr(index: usize) -> usize {
    FIRST_CASE + index * CASE_STRIDE
}

/// Builds a ROM whose entry point calls each case's code as a function, analyzes it, and
/// renders the LLIL of every case under its name.
pub fn analyze_cases(rom_name: &str, cases: &[(&str, Vec<u8>)]) -> String {
    use std::fmt::Write;

    let mut rom = rom_with_header(0x8000);

    // _start: JP main
    let [lo, hi, ..] = MAIN.to_le_bytes();
    rom[0x100..0x103].copy_from_slice(&[0xC3, lo, hi]);

    let mut main = Vec::new();
    for index in 0..cases.len() {
        let [lo, hi, ..] = case_addr(index).to_le_bytes();
        main.extend([0xCD, lo, hi]); // CALL case
    }
    main.push(0x76); // HALT
    rom[MAIN..MAIN + main.len()].copy_from_slice(&main);

    for (index, (name, code)) in cases.iter().enumerate() {
        assert!(code.len() <= CASE_STRIDE, "case {name} is too long");
        let addr = case_addr(index);
        rom[addr..addr + code.len()].copy_from_slice(code);
    }

    let view = load_rom(rom_name, &rom);
    let functions = function_llil(&view);
    view.file().close();

    let mut report = String::new();
    for (index, (name, _)) in cases.iter().enumerate() {
        let addr = case_addr(index) as u64;
        let (_, lines) = functions
            .iter()
            .find(|(start, _)| *start == addr)
            .unwrap_or_else(|| panic!("no function for {name} at {addr:#x}"));
        writeln!(report, "## {name}").unwrap();
        for line in lines {
            writeln!(report, "  {line}").unwrap();
        }
    }
    report
}
