#[cfg(test)]
mod tests {
    use bsp::BSP;

    #[test]
    fn test_fill() {
        let mut bsp = BSP::new();
        bsp.init();

        let mut a = [0u32; 8];
        let mut b = [0u32; 8];
        assert_eq!(bsp.random.fill(&mut a), Ok(()));
        assert_eq!(bsp.random.fill(&mut b), Ok(()));
        assert_ne!(a, b);
    }

    #[test]
    fn test_u128() {
        let mut bsp = BSP::new();
        bsp.init();

        let a = bsp.random.u128().unwrap();
        let b = bsp.random.u128().unwrap();
        assert_ne!(a, b);
    }
}
