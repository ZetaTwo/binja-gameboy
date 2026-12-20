//! Binary Ninja plugin for Game Boy ROMs: the LR35902 architecture and a ROM loader.

mod arch;
mod banking;
mod cartridge;
mod constants;
mod disasm;
mod dispatch;
mod hardware;
mod helpers;
mod interrupts;
mod lift;
mod opcodes;
mod registers;
mod targets;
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
    if banking::register_activity().is_err() {
        tracing::error!("failed to add the bank switch activity to the analysis workflow");
    }
    if helpers::register_activity().is_err() {
        tracing::error!("failed to add the bank switch helper activity to the analysis workflow");
    }
    if targets::register_activity().is_err() {
        tracing::error!("failed to add the switchable target activity to the analysis workflow");
    }
    if dispatch::register_activity().is_err() {
        tracing::error!("failed to add the dispatcher activity to the analysis workflow");
    }
    if interrupts::register_activity().is_err() {
        tracing::error!("failed to add the interrupt handler activity to the analysis workflow");
    }
}

#[no_mangle]
#[allow(non_snake_case)]
pub extern "C" fn CorePluginInit() -> bool {
    binaryninja::tracing_init!("Gameboy");
    register();
    true
}
