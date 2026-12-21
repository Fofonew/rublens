//! Price of an offer placed under another one.

/// Closest multiple of `step` strictly below `amount`, to sell before the
/// offer at that price: 49 233 → 49 200 and 36 000 → 35 900 with 100. The step
/// gets smaller for small amounts (1 000 → 990), which would lose too much.
/// `step` 0 keeps the price.
pub fn undercut(amount: u64, step: u64) -> u64 {
    if step == 0 || amount <= 1 {
        return amount;
    }
    let mut step = step;
    while step >= 10 && amount <= step * 10 {
        step /= 10;
    }
    // Below one step, only a price of 1 less is left.
    match (amount - 1) / step * step {
        0 => amount - 1,
        below => below,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn always_below_the_price() {
        assert_eq!(undercut(49_233, 100), 49_200);
        // Already round: one step lower, or the offer would only match it.
        assert_eq!(undercut(36_000, 100), 35_900);
        assert_eq!(undercut(36_001, 100), 36_000);
        assert_eq!(undercut(49_233, 1000), 49_000);
        assert_eq!(undercut(49_233, 1), 49_232);
        assert_eq!([undercut(1_000, 100), undercut(425, 100), undercut(420, 100)], [990, 420, 410]);
        assert_eq!([undercut(100, 100), undercut(10, 100), undercut(2, 100)], [99, 9, 1]);
        for amount in 2..3_000 {
            for step in [1, 7, 50, 100, 1_000] {
                let price = undercut(amount, step);
                assert!(price > 0 && price < amount, "{amount} with {step}: {price}");
            }
        }
    }

    #[test]
    fn prices_left_as_they_are() {
        assert_eq!(undercut(36_000, 0), 36_000);
        assert_eq!([undercut(1, 100), undercut(0, 100)], [1, 0]);
    }
}
