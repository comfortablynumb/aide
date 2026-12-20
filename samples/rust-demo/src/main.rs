//! A tiny program for trying AIDE: run it, break it, debug it.

/// Sums the squares of the numbers `1..=limit`.
fn sum_of_squares(limit: u64) -> u64 {
    let mut total = 0;

    for number in 1..=limit {
        total += number * number;
    }

    total
}

fn main() {
    let limit = 10;
    let total = sum_of_squares(limit);
    println!("sum of squares up to {limit} = {total}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_small_ranges() {
        assert_eq!(sum_of_squares(3), 14);
    }

    #[test]
    fn empty_range_is_zero() {
        assert_eq!(sum_of_squares(0), 0);
    }
}
