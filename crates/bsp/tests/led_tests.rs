#![no_std]

#[cfg(feature = "std")]
extern crate std;

#[cfg(test)]
mod tests {
    use bsp::led::{self, Color, Led};
    use core::ptr;
    use hal::cpu::{self, TIM3};

    /// The duty of the red, green and blue channels.
    fn duty() -> (u32, u32, u32) {
        (
            hal::read!(TIM3.ccr1),
            hal::read!(TIM3.ccr2),
            hal::read!(TIM3.ccr3),
        )
    }

    #[test]
    fn test_led_colors() {
        hal::init(0);
        Led::new().init();
        assert_eq!(duty(), (0, 0, 0));

        led::set(Color::White);
        assert_eq!(duty(), (255, 255, 255));

        led::set(Color::Yellow);
        assert_eq!(duty(), (255, 255, 0));

        led::set(Color::Orange);
        assert_eq!(duty(), (255, 96, 0));

        led::set_rgb(1, 2, 3);
        assert_eq!(duty(), (1, 2, 3));

        led::set(Color::Black);
        assert_eq!(duty(), (0, 0, 0));
    }
}
