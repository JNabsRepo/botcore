//! Exact integer arithmetic for forecast scores. No floating point anywhere,
//! so every platform (native and WebAssembly) produces identical bytes.
//!
//! Forecasts are basis points (0..=10000). One squared error is an integer in
//! bps² (1 bps² = 10⁻⁸). Means are reduced fractions.
use super::Big;
use serde_json::{Value as V, json};

pub const SCALE: i128 = 10_000;
pub const SQ: i128 = SCALE * SCALE;

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// A signed, reduced fraction with a positive denominator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frac {
    pub num: i128,
    pub den: u128,
}
impl Frac {
    pub fn new(num: i128, den: u128) -> Option<Self> {
        if den == 0 {
            return None;
        }
        let g = gcd(num.unsigned_abs(), den).max(1);
        Some(Self {
            num: num / g as i128,
            den: den / g,
        })
    }
    /// Mean of a bps² sum over `n` events, as a probability-squared fraction.
    pub fn brier(sum_bps2: i128, n: u64) -> Option<Self> {
        Self::new(sum_bps2, n as u128 * SQ as u128)
    }
    pub fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        // a/b vs c/d with b,d > 0: compare a*d with c*b. Values here stay far
        // below the i128 range (sums ≤ 10^16, denominators ≤ 10^16).
        (self.num * o.den as i128).cmp(&(o.num * self.den as i128))
    }
    pub fn text(&self) -> String {
        format!("{}/{}", self.num, self.den)
    }
    /// Exact decimal when it terminates, otherwise half-even to 8 places.
    pub fn decimal(&self) -> (String, bool) {
        let mut d = self.den;
        while d.is_multiple_of(2) {
            d /= 2
        }
        while d.is_multiple_of(5) {
            d /= 5
        }
        let exact = d == 1;
        let neg = self.num < 0;
        let a = self.num.unsigned_abs();
        let whole = a / self.den;
        let mut rem = a % self.den;
        let mut digits = String::new();
        if exact {
            while rem != 0 {
                rem *= 10;
                digits.push(char::from(b'0' + (rem / self.den) as u8));
                rem %= self.den;
            }
        } else {
            // Eight digits, then round half to even on the remainder.
            let mut q: u128 = 0;
            for _ in 0..8 {
                rem *= 10;
                q = q * 10 + rem / self.den;
                rem %= self.den;
            }
            let twice = rem * 2;
            let up = twice > self.den || (twice == self.den && q % 2 == 1);
            let mut total = whole * 100_000_000 + q + up as u128;
            let w = total / 100_000_000;
            total %= 100_000_000;
            let s = format!("{}{w}.{total:08}", if neg { "-" } else { "" });
            return (s, false);
        }
        let mut s = format!(
            "{}{whole}",
            if neg && (whole > 0 || !digits.is_empty()) {
                "-"
            } else {
                ""
            }
        );
        if !digits.is_empty() {
            s.push('.');
            s.push_str(&digits);
        }
        (s, true)
    }
    pub fn json(&self) -> V {
        let (decimal, exact) = self.decimal();
        json!({"fraction":self.text(),"decimal":decimal,"exact":exact})
    }
}

fn isqrt(n: u128) -> u128 {
    if n < 2 {
        return n;
    }
    let mut x = 1u128 << (((128 - n.leading_zeros()) / 2) + 1);
    loop {
        let y = (x + n / x) / 2;
        if y >= x {
            return x;
        }
        x = y;
    }
}
fn ceil_sqrt(n: u128) -> u128 {
    let r = isqrt(n);
    if r * r == n { r } else { r + 1 }
}

/// 95% Wilson score interval for `x` successes in `n`, with z = 196/100,
/// returned in basis points, widened outward by integer rounding.
pub fn wilson_bps(x: u64, n: u64) -> Option<(u64, u64)> {
    if n == 0 || x > n {
        return None;
    }
    let (a, b) = (196u128, 100u128);
    let (x, n) = (x as u128, n as u128);
    let q = 4 * b * b * x * (n - x) + a * a * n;
    let root = ceil_sqrt(q * n);
    let center = 2 * b * b * n * x + a * a * n;
    let den = 2 * n * (b * b * n + a * a);
    let lo = center.saturating_sub(a * root) * 10_000 / den;
    let hi = ((center + a * root) * 10_000).div_ceil(den).min(10_000);
    Some((lo as u64, hi as u64))
}

/// Exact P(Bin(n, 1/2) <= k) <= 1/40 test, using the existing exact big
/// integers. Returns the largest k (count of order statistics to trim from
/// each side) for a two-sided 95% distribution-free interval of the median,
/// or None when n is too small for any such interval.
pub fn median_trim(n: u64) -> Option<u64> {
    if n == 0 {
        return None;
    }
    let mut den = Big(vec![1]);
    for _ in 0..n {
        den.mul(2)
    }
    let mut c = Big(vec![1]);
    let mut sum = c.clone();
    let mut best = None;
    for k in 0..n {
        // sum = Σ_{i<=k} C(n,i). Accept k+1 trimmed values if 40*sum <= 2^n.
        let mut t = sum.clone();
        t.mul(40);
        if le(&t, &den) {
            best = Some(k + 1)
        } else {
            break;
        }
        c.mul(n - k);
        c.div(k + 1);
        sum.add(&c);
    }
    best.filter(|k| *k * 2 <= n)
}
fn le(a: &Big, b: &Big) -> bool {
    let trim = |v: &Big| {
        let mut l = v.0.len();
        while l > 1 && v.0[l - 1] == 0 {
            l -= 1
        }
        l
    };
    let (la, lb) = (trim(a), trim(b));
    la < lb || (la == lb && a.0[..la].iter().rev().cmp(b.0[..lb].iter().rev()).is_le())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn brier_fractions_are_exact() {
        // Examples.json learning: 0.25, 0.19 and 0.39.
        let b = Frac::brier(4 * 25_000_000, 4).unwrap();
        assert_eq!(
            (b.text(), b.decimal()),
            ("1/4".into(), ("0.25".into(), true))
        );
        let c = Frac::brier(1_000_000 + 3 * 25_000_000, 4).unwrap();
        assert_eq!(c.decimal(), ("0.19".into(), true));
        let c2 = Frac::brier(81_000_000 + 3 * 25_000_000, 4).unwrap();
        assert_eq!(c2.decimal(), ("0.39".into(), true));
        let third = Frac::new(1, 3).unwrap();
        assert_eq!(third.decimal(), ("0.33333333".into(), false));
        let two_thirds = Frac::new(-2, 3).unwrap();
        assert_eq!(two_thirds.decimal(), ("-0.66666667".into(), false));
        assert_eq!(
            Frac::new(-14, 100).unwrap().decimal(),
            ("-0.14".into(), true)
        );
        assert_eq!(Frac::new(0, 7).unwrap().decimal(), ("0".into(), true));
        // Half-even: 0.123456785 -> 0.12345678; 0.123456795 -> 0.1234568.
        assert_eq!(
            Frac::new(123_456_785, 1_000_000_000).unwrap().decimal().0,
            "0.123456785"
        );
        let r = Frac::new(1, 3 * 1_000_000_000).unwrap();
        assert_eq!(r.decimal(), ("0.00000000".into(), false));
    }
    #[test]
    fn wilson_bounds_bracket_the_rate() {
        assert_eq!(wilson_bps(0, 0), None);
        let (lo, hi) = wilson_bps(5, 10).unwrap();
        // Published 95% Wilson interval for 5/10 is 0.2366..0.7634.
        assert_eq!((lo, hi), (2365, 7635));
        let (lo, hi) = wilson_bps(0, 4).unwrap();
        assert_eq!(lo, 0);
        assert!(hi > 4000 && hi < 5000, "{hi}");
        let (lo, hi) = wilson_bps(20, 20).unwrap();
        assert!(lo > 8300 && hi == 10_000, "{lo}");
    }
    #[test]
    fn median_interval_needs_six_families() {
        assert_eq!(median_trim(5), None);
        // n=6: P(X<=0) = 1/64 <= 1/40, so trim one from each side.
        assert_eq!(median_trim(6), Some(1));
        // n=20: P(X<=5) = 21700/1048576 <= 0.025 < P(X<=6).
        assert_eq!(median_trim(20), Some(6));
    }
}
