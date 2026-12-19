//! Decimal digits of a double, rounded half away from zero as JavaScript formats them.

/// `0.d1d2d3... * 10^point`, no sign. Zero has no digits.
#[derive(Clone)]
pub struct Decimal {
    digits: Vec<u8>,
    point: i32,
}

impl Decimal {
    /// The shortest digits that read back as `x`: what `Intl.NumberFormat` rounds, so 1.005
    /// to two places is 1.01.
    pub fn shortest(x: f64) -> Self {
        Self::from_sci(&format!("{:e}", x.abs()))
    }

    /// The exact value, which `toFixed` and `toPrecision` round. Sixty digits decide any tie.
    pub fn exact(x: f64) -> Self {
        Self::from_sci(&format!("{:.60e}", x.abs()))
    }

    fn from_sci(s: &str) -> Self {
        let (mantissa, exp) = s.split_once('e').unwrap_or((s, "0"));
        let mut digits: Vec<u8> = mantissa
            .bytes()
            .filter(u8::is_ascii_digit)
            .map(|b| b - b'0')
            .collect();
        while digits.last() == Some(&0) {
            digits.pop();
        }
        let point = if digits.is_empty() {
            0
        } else {
            exp.parse::<i32>().unwrap_or(0) + 1
        };
        Decimal { digits, point }
    }

    /// Digits before the decimal point (0 or less for a value below 1).
    pub fn int_len(&self) -> i32 {
        self.point
    }

    /// Divide by `10^n`.
    pub fn shift(mut self, n: i32) -> Self {
        if !self.digits.is_empty() {
            self.point -= n;
        }
        self
    }

    /// Keep `places` digits after the point.
    pub fn round(mut self, places: i32) -> Self {
        let keep = self.point + places;
        if keep < 0 {
            self.digits.clear();
        } else if (keep as usize) < self.digits.len() {
            let up = self.digits[keep as usize] >= 5;
            self.digits.truncate(keep as usize);
            if up {
                let mut i = self.digits.len();
                loop {
                    if i == 0 {
                        self.digits.insert(0, 1);
                        self.point += 1;
                        break;
                    }
                    i -= 1;
                    if self.digits[i] < 9 {
                        self.digits[i] += 1;
                        break;
                    }
                    self.digits[i] = 0;
                }
            }
            while self.digits.last() == Some(&0) {
                self.digits.pop();
            }
        }
        if self.digits.is_empty() {
            self.point = 0;
        }
        self
    }

    /// Plain digits, with at least `min_frac` after the point. A comma goes between groups of
    /// three once there are `group_from` digits before it.
    pub fn plain(&self, min_frac: usize, group_from: usize) -> String {
        let digit = |i: i32| -> char {
            usize::try_from(i)
                .ok()
                .and_then(|i| self.digits.get(i))
                .map_or('0', |d| (b'0' + d) as char)
        };
        let int_len = self.point.max(1);
        let mut out = String::new();
        for i in 0..int_len {
            let left = int_len - i;
            if i > 0 && left % 3 == 0 && int_len as usize >= group_from {
                out.push(',');
            }
            out.push(digit(self.point - left));
        }
        let frac = (self.digits.len() as i32 - self.point).max(min_frac as i32);
        if frac > 0 {
            out.push('.');
            (0..frac).for_each(|i| out.push(digit(self.point + i)));
        }
        out
    }
}

/// JavaScript's `Number(x.toFixed(places))`.
pub fn to_fixed(x: f64, places: i32) -> f64 {
    if x.abs() >= 1e21 {
        return x;
    }
    read_back(x, Decimal::exact(x).round(places))
}

/// JavaScript's `Number(x.toPrecision(digits))`.
pub fn to_precision(x: f64, digits: i32) -> f64 {
    let d = Decimal::exact(x);
    let places = digits - d.int_len();
    read_back(x, d.round(places))
}

fn read_back(x: f64, d: Decimal) -> f64 {
    let n: f64 = d.plain(0, usize::MAX).parse().unwrap_or(f64::NAN);
    if x < 0.0 {
        -n
    } else {
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_as_javascript_does() {
        let f = |x: f64, p: i32, min: usize| Decimal::shortest(x).round(p).plain(min, 4);
        assert_eq!(f(1.005, 2, 2), "1.01");
        assert_eq!(f(999.995, 2, 2), "1,000.00");
        assert_eq!(f(0.04, 1, 0), "0");
        assert_eq!(f(0.05, 1, 0), "0.1");
        assert_eq!(f(0.0, 0, 2), "0.00");
        assert_eq!(f(1234567.5, 0, 0), "1,234,568");
        assert_eq!(f(1e21, 2, 0), "1,000,000,000,000,000,000,000");
        // The exact value of 1.005 is below it; 0.125 is exact, so it is a real tie.
        assert_eq!(to_fixed(1.005, 2), 1.0);
        assert_eq!(to_fixed(-0.125, 2), -0.13);
        assert_eq!(to_precision(0.1 * 3.0, 12), 0.3);
    }
}
