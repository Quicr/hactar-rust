#![no_std]

#[cfg(feature = "std")]
extern crate std;

#[cfg(test)]
mod tests {
    use core::ptr;
    use hal::cpu::{self, TIM3};
    use hal::pwm;

    #[test]
    fn test_init_starts_off() {
        for (active_low, ccer) in [(false, 0x111), (true, 0x333)] {
            hal::init(0);
            pwm::init3(active_low);

            // enable and polarity bits of channels 1 to 3
            assert_eq!(hal::read!(TIM3.ccer), ccer);
            // PWM mode 1 with preload
            assert_eq!(hal::read!(TIM3.ccmr1), 0x6868);
            assert_eq!(hal::read!(TIM3.ccmr2), 0x0068);

            assert_eq!(hal::read!(TIM3.ccr1), 0);
            assert_eq!(hal::read!(TIM3.ccr2), 0);
            assert_eq!(hal::read!(TIM3.ccr3), 0);
            assert_eq!(hal::read!(TIM3.cr1), 1);
        }
    }

    #[test]
    fn test_full_duty_is_always_on() {
        hal::init(0);
        pwm::init3(false);
        pwm::set3(255, 128, 1);

        // always on needs the duty to be above the highest count
        assert!(hal::read!(TIM3.ccr1) > hal::read!(TIM3.arr));
        assert_eq!(hal::read!(TIM3.ccr2), 128);
        assert_eq!(hal::read!(TIM3.ccr3), 1);
    }
}
