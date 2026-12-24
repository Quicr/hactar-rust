#![no_std]

#[cfg(feature = "std")]
extern crate std;

#[cfg(test)]
mod tests {
    use core::ptr;
    use hal::cpu::{self, GPIOA, IRQ, NVIC, RCC, USART2};
    use hal::{gpio, uart};

    fn init2() {
        hal::init(0);
        uart::init2(460_800, gpio::Pin(GPIOA, 2), gpio::Pin(GPIOA, 3));
    }

    #[test]
    fn test_init2_registers() {
        init2();

        // USART2EN
        assert_eq!(hal::read!(RCC.apb1enr[17;1]), 1);

        // 42 MHz / (16 * 460800) = 5.697, which is 5 and 11/16
        assert_eq!(hal::read!(USART2.brr), (5 << 4) | 11);

        // UE, RXNEIE, TE and RE, with 8 data bits and no parity
        let cr1 = (1 << 13) | (1 << 5) | (1 << 3) | (1 << 2);
        assert_eq!(hal::read!(USART2.cr1), cr1);
        // 1 stop bit
        assert_eq!(hal::read!(USART2.cr2), 0);

        assert_eq!(hal::read!(NVIC.iser1), 1 << (IRQ::USART2 - 32));
    }

    #[test]
    fn test_init2_pins() {
        init2();

        // PA2 and PA3 are in alternate function mode, using AF7
        assert_eq!(hal::read!(GPIOA.moder[4;4]), 0b1010);
        assert_eq!(hal::read!(GPIOA.afrl[8;8]), 0x77);
    }

    #[test]
    fn test_write2() {
        init2();
        uart::write2(b'K');
        assert_eq!(hal::read!(USART2.dr), b'K' as u32);
    }

    #[test]
    fn test_receive2_starts_empty() {
        init2();
        assert_eq!(uart::rx_capacity2(), 256);
        assert_eq!(uart::available2(), 0);
        assert!(uart::empty2());
    }
}
