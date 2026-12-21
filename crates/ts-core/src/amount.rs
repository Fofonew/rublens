//! Rounding of a price before it is offered on the flea market.

/// Rounds down to a multiple of `step`: 49 233 → 49 200 with 100. The step gets
/// smaller for small amounts (425 → 420), which would lose too much.
pub fn round_down(amount: u64, step: u64) -> u64 {
    let mut step = step.max(1);
    while step >= 10 && amount < step * 10 {
        step /= 10;
    }
    amount - amount % step
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding() {
        assert_eq!(round_down(49_233, 100), 49_200);
        assert_eq!(round_down(49_200, 100), 49_200);
        assert_eq!(round_down(49_233, 1000), 49_000);
        assert_eq!(round_down(49_233, 1), 49_233);
        assert_eq!(round_down(425, 100), 420);
        assert_eq!(round_down(7, 100), 7);
        assert_eq!(round_down(0, 0), 0);
    }
}
