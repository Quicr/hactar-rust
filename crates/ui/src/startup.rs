//! Startup code for ARM Cortex-M microcontrollers
//!
//! The `Reset_Handler` function is the entry point of the program
//! and is called after the microcontroller is reset. It initializes
//! the `.bss` and `.data` sections, and then calls the `main` function.
//!
//! The `Default_Handler` function is an exception handler that is called
//! when an exception with no specific handler is raised. It turns on
//! the red LED, reports the fault to the MGMT CPU and stops.
//!
//! The `ISRXxx` functions are interrupt handlers that are called when a
//! specific interrupt is raised. They override the weak symbols in the
//! interrupt table in `hal::svd_stm32f405::ISR`.
//!
//! More information about the startup process can be found in
//! the [Cortex-M4 Technical Reference Manual](https://documentation-service.arm.com/static/5f19da2a20b7cf4bc524d99a).
//!
//! The code in this module is closely tied to the linker configuration
//! script in the `linker.ld` file.
//!

#[cfg(not(feature = "std"))]
use crate::semihost;

#[cfg(not(feature = "std"))]
use core::ptr;

#[cfg(not(feature = "std"))]
use hal::cpu::{self, FPU_CPACR, SCB};

#[cfg(not(feature = "std"))]
use super::stack::STACK_PAINT_BYTE;

#[cfg(not(feature = "std"))]
#[allow(unused_imports)]
use core::panic::PanicInfo;

#[cfg(target_arch = "arm")]
#[cfg(not(feature = "std"))]
#[inline(never)]
#[panic_handler]
fn panic(panic: &PanicInfo) -> ! {
    if crate::crash::begin() {
        let (file, line) = panic.location().map_or(("?", 0), |l| (l.file(), l.line()));
        // There is only a str if the message has no arguments. Anything else would
        // need core::fmt.
        let text = panic.message().as_str().unwrap_or("(formatted message)");
        nstd::error!("PANIC {}:{}: {}", file.as_bytes(), line, text.as_bytes());
        crate::crash::backtrace();
    }
    loop {
        core::hint::spin_loop();
        #[cfg(feature = "exit")]
        crate::semihost::exit(1);
    }
}

unsafe extern "C" {
    static mut _sbss: u8;
    static _ebss: u8;
    static mut _sdata: u8;
    static _edata: u8;
    static _sidata: u8;
    static _estack: u8;
    static mut _heap_start: u8;
}

#[cfg(not(feature = "std"))]
#[unsafe(no_mangle)]
#[inline(never)]
#[allow(static_mut_refs)]
pub extern "C" fn Reset_Handler() -> ! {
    // set vector table to one at start of flash from mem405.x
    hal::write!(SCB.vtor, 0x0800_0000);

    // Enable floating point - see PM0214
    // CP is the 4 bit field giving full access to coprocessors 10 and 11
    hal::write!(FPU_CPACR.cpacr[CP;4], 0b1111);
    unsafe {
        core::arch::asm!("dsb", "isb");
    }
    unsafe {
        // initialize the BSS section with zeros
        let count = &_ebss as *const u8 as usize - &_sbss as *const u8 as usize;
        ptr::write_bytes(&mut _sbss as *mut u8, 0, count);
    }
    unsafe {
        // initialize the DATA section with the data from the flash
        let count = &_edata as *const u8 as usize - &_sdata as *const u8 as usize;
        ptr::copy_nonoverlapping(&_sidata as *const u8, &mut _sdata as *mut u8, count);
    }
    unsafe {
        // Paint the heap and stack area with STACK_PAINT_BYTE (0xC5) so that
        // stack::used_below() can later find the deepest point the stack reached.
        // The top 100 bytes are skipped because this function's own stack
        // frame lives there.
        let count = &_estack as *const u8 as usize - &_heap_start as *const u8 as usize - 100;
        ptr::write_bytes(&mut _heap_start as *mut u8, STACK_PAINT_BYTE, count);
    }

    crate::reset();
}

#[cfg(target_arch = "arm")]
#[cfg(not(feature = "std"))]
#[inline(never)]
#[unsafe(no_mangle)]
pub extern "C" fn Default_Handler() {
    // The low 9 bits are the exception number, such as 3 for a hard fault. For an
    // interrupt it is the interrupt number plus 16.
    let exception = hal::read!(SCB.icsr) & 0x1FF;
    if crate::crash::begin() {
        nstd::error!(
            "FAULT exception {} CFSR=0x{} HFSR=0x{} BFAR=0x{}",
            exception,
            crate::crash::hex(hal::read!(SCB.cfsr)),
            crate::crash::hex(hal::read!(SCB.hfsr)),
            crate::crash::hex(hal::read!(SCB.bfar)),
        );
        crate::crash::backtrace();
    }
    // a fault or an unexpected interrupt is a failure
    semihost::exit(1);
}

#[cfg(feature = "std")]
#[unsafe(no_mangle)]
pub extern "C" fn Default_Handler() {
    #[cfg(not(test))]
    panic!("Default_Handler should never be called in simulation");
}

#[cfg(not(feature = "std"))]
#[unsafe(no_mangle)]
pub extern "C" fn Exception_Handler_NMI() {
    Default_Handler();
}

#[cfg(not(feature = "std"))]
#[unsafe(no_mangle)]
pub extern "C" fn Exception_Handler_HardFault() {
    Default_Handler();
}

#[cfg(not(feature = "std"))]
#[unsafe(no_mangle)]
pub extern "C" fn Exception_Handler_MemManage() {
    Default_Handler();
}

#[cfg(not(feature = "std"))]
#[unsafe(no_mangle)]
pub extern "C" fn Exception_Handler_BusFault() {
    Default_Handler();
}

#[cfg(not(feature = "std"))]
#[unsafe(no_mangle)]
pub extern "C" fn Exception_Handler_UsageFault() {
    Default_Handler();
}

#[cfg(not(feature = "std"))]
#[unsafe(no_mangle)]
pub extern "C" fn Exception_Handler_SVCall() {
    Default_Handler();
}

#[cfg(not(feature = "std"))]
#[unsafe(no_mangle)]
pub extern "C" fn Exception_Handler_DebugMonitor() {
    Default_Handler();
}

#[cfg(not(feature = "std"))]
#[unsafe(no_mangle)]

pub extern "C" fn Exception_Handler_PendSV() {
    Default_Handler();
}
#[cfg(not(feature = "std"))]
#[unsafe(no_mangle)]
pub extern "C" fn Exception_Handler_SysTick() {
    Default_Handler();
}

#[cfg(not(feature = "std"))]
#[unsafe(no_mangle)]
pub extern "C" fn ISRTim2() {
    hal::timer::handle_tim2_irq();
}

#[allow(dead_code)]
pub union IrqVector {
    not_used: u32,
    handler: unsafe extern "C" fn(),
}

// Nothing in the Rust code reads Reset_Vector or Exceptions; only the CPU
// does, at reset and on each interrupt. #[used] stops the compiler from
// throwing them away as unused, and KEEP() in the linker script stops the
// linker from doing the same.
#[cfg(target_arch = "arm")]
#[unsafe(link_section = ".vector_table.reset_vector")]
#[unsafe(no_mangle)]
#[used]
pub static Reset_Vector: extern "C" fn() -> ! = Reset_Handler;

#[cfg(target_arch = "arm")]
#[unsafe(link_section = ".vector_table.exceptions")]
#[unsafe(no_mangle)]
#[used]
pub static Exceptions: [IrqVector; 14] = [
    IrqVector {
        handler: Exception_Handler_NMI,
    }, // NMI
    IrqVector {
        handler: Exception_Handler_HardFault,
    }, // hard fault
    IrqVector {
        handler: Exception_Handler_MemManage,
    }, // mem manager
    IrqVector {
        handler: Exception_Handler_BusFault,
    }, // bus fault
    IrqVector {
        handler: Exception_Handler_UsageFault,
    }, // usage
    IrqVector { not_used: 0 },
    IrqVector { not_used: 0 },
    IrqVector { not_used: 0 },
    IrqVector { not_used: 0 },
    IrqVector {
        handler: Exception_Handler_SVCall,
    }, // SVC
    IrqVector {
        handler: Exception_Handler_DebugMonitor,
    }, // Debug Monitor
    IrqVector { not_used: 0 },
    IrqVector {
        handler: Exception_Handler_PendSV,
    }, // Pend  SV
    IrqVector {
        handler: Exception_Handler_SysTick,
    }, // Sys Timer
];

#[cfg(test)]
mod tests {

    #[cfg(feature = "std")]
    #[test]
    fn test_default_handler() {
        use super::Default_Handler;
        Default_Handler();
    }
}
