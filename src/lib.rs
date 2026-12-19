//! Binary Ninja plugin for Game Boy ROMs: the LR35902 architecture and a ROM loader.

mod arch;
mod disasm;
mod hardware;
mod lift;
mod opcodes;
mod registers;
mod view;

use binaryninja::architecture::register_architecture;
use binaryninja::binary_view::register_binary_view_type;

/// Registers the LR35902 architecture and the Game Boy ROM view with the core.
///
/// Call this once per process; [`CorePluginInit`] does so when Binary Ninja loads the plugin.
pub fn register() {
    register_architecture(arch::ARCH_NAME, |custom_handle, handle| {
        arch::Lr35902::new(handle, custom_handle)
    });
    register_binary_view_type(view::GameboyRomViewType);
}

#[no_mangle]
#[allow(non_snake_case)]
pub extern "C" fn CorePluginInit() -> bool {
    binaryninja::tracing_init!("Gameboy");
    register();
    true
}
