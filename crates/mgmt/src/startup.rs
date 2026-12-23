//! Startup code for ARM Cortex-M microcontrollers
//!
//! The `Reset_Handler` function is the entry point of the program
//! and is called after the microcontroller is reset. It initializes
//! the `.bss` and `.data` sections, and then calls the `main` function.
//!
//! The `Default_Handler` function is an exception handler that is called
//! when an exception with no specific handler is raised. It simply
//! turns on the red LED and enters an infinite loop.
//!
//! Interrupts are dispatched through the `__INTERRUPTS` table in
//! `hal::svd_stm32f0x2`. To handle one, define a function with its `ISRxxx`
//! name; any interrupt without one goes to `Default_Handler`.
//!
//! More information about the startup process can be found in
//! the [Cortex-M4 Technical Reference Manual](https://documentation-service.arm.com/static/5f19da2a20b7cf4bc524d99a).
//!
//! The code in this module is closely tied to the linker configuration
//! script in the `linker.ld` file.
//!

use core::ptr;

use super::stack::STACK_PAINT_BYTE;

#[allow(unused_imports)]
use core::panic::PanicInfo;
use hal::{cpu, gpio};

#[cfg(target_arch = "arm")]
#[inline(never)]
#[panic_handler]
fn panic(_panic: &PanicInfo) -> ! {
    const LED_RED_PIN: gpio::Pin = gpio::Pin(cpu::GPIOA, 4);
    const LED_GREEN_PIN: gpio::Pin = gpio::Pin(cpu::GPIOA, 6);
    const LED_BLUE_PIN: gpio::Pin = gpio::Pin(cpu::GPIOA, 7);

    LED_RED_PIN.output_push_pull();
    LED_GREEN_PIN.output_push_pull();
    LED_BLUE_PIN.output_push_pull();

    LED_RED_PIN.low();
    LED_GREEN_PIN.high();
    LED_BLUE_PIN.high();

    loop {}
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

#[unsafe(no_mangle)]
#[inline(never)]
#[allow(static_mut_refs)]
pub extern "C" fn Reset_Handler() -> ! {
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
        // stack::usage() can later find the deepest point the stack reached.
        // The top 100 bytes are skipped because this function's own stack
        // frame lives there.
        let count = &_estack as *const u8 as usize - &_heap_start as *const u8 as usize - 100;
        ptr::write_bytes(&mut _heap_start as *mut u8, STACK_PAINT_BYTE, count);
    }

    crate::reset();
}

#[cfg(target_arch = "arm")]
#[inline(never)]
#[unsafe(no_mangle)]
pub extern "C" fn Default_Handler() {
    const LED_RED_PIN: gpio::Pin = gpio::Pin(cpu::GPIOA, 4);
    const LED_GREEN_PIN: gpio::Pin = gpio::Pin(cpu::GPIOA, 6);
    const LED_BLUE_PIN: gpio::Pin = gpio::Pin(cpu::GPIOA, 7);

    LED_GREEN_PIN.output_push_pull();
    LED_RED_PIN.output_push_pull();
    LED_BLUE_PIN.output_push_pull();

    LED_GREEN_PIN.high();
    LED_RED_PIN.low();
    LED_BLUE_PIN.high();

    #[allow(unreachable_code)]
    loop {}
}

#[unsafe(no_mangle)]
pub extern "C" fn Exception_Handler_NMI() {
    Default_Handler();
}

#[unsafe(no_mangle)]
pub extern "C" fn Exception_Handler_HardFault() {
    Default_Handler();
}

#[unsafe(no_mangle)]
pub extern "C" fn Exception_Handler_SVCall() {
    Default_Handler();
}

#[unsafe(no_mangle)]
pub extern "C" fn Exception_Handler_PendSV() {
    Default_Handler();
}

#[unsafe(no_mangle)]
pub extern "C" fn Exception_Handler_SysTick() {
    Default_Handler();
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
    // Core exceptions, numbered by exception number
    IrqVector {
        handler: Exception_Handler_NMI,
    }, // 2 NMI
    IrqVector {
        handler: Exception_Handler_HardFault,
    }, // 3 HardFault
    IrqVector { not_used: 0 }, // 4 reserved
    IrqVector { not_used: 0 }, // 5 reserved
    IrqVector { not_used: 0 }, // 6 reserved
    IrqVector { not_used: 0 }, // 7 reserved
    IrqVector { not_used: 0 }, // 8 reserved
    IrqVector { not_used: 0 }, // 9 reserved
    IrqVector { not_used: 0 }, // 10 reserved
    IrqVector {
        handler: Exception_Handler_SVCall,
    }, // 11 SVCall
    IrqVector { not_used: 0 }, // 12 reserved
    IrqVector { not_used: 0 }, // 13 reserved
    IrqVector {
        handler: Exception_Handler_PendSV,
    }, // 14 PendSV
    IrqVector {
        handler: Exception_Handler_SysTick,
    }, // 15 SysTick
];
