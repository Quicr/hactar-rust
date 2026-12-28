#[cfg(test)]
mod tests {
    use bsp::BSP;

    #[test]
    fn test_fill() {
        let mut bsp = BSP::new();
        bsp.init();

        let mut a = [0u32; 8];
        let mut b = [0u32; 8];
        bsp.random.fill(&mut a);
        bsp.random.fill(&mut b);
        assert_ne!(a, b);
    }

    #[test]
    fn test_u128() {
        let mut bsp = BSP::new();
        bsp.init();

        let a = bsp.random.u128();
        let b = bsp.random.u128();
        assert_ne!(a, b);
    }
}
