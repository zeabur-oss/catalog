//! The canonical text of a resource quantity.
//!
//! It is the text
//! [`resource.Quantity`](https://pkg.go.dev/k8s.io/apimachinery/pkg/api/resource#Quantity) of
//! apimachinery v0.37.2 writes: `0.5` becomes `500m` and `1024Mi` becomes `1Gi`, and a value
//! already in canonical form keeps the text it was written with. [`Quantity`] is its value, which
//! sums and compares as Go's does.

use std::cmp::Ordering;
use std::fmt;

/// How a quantity is written: its suffix picks the format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    /// `e3`, `E-2`.
    DecimalExponent,
    /// `Ki` … `Ei`.
    BinarySi,
    /// `n` … `E`, or no suffix.
    DecimalSi,
}

const DECIMAL: [(&str, i32); 10] = [
    ("n", -9),
    ("u", -6),
    ("m", -3),
    ("", 0),
    ("k", 3),
    ("M", 6),
    ("G", 9),
    ("T", 12),
    ("P", 15),
    ("E", 18),
];
const BINARY: [(&str, u32); 6] = [
    ("Ki", 10),
    ("Mi", 20),
    ("Gi", 30),
    ("Ti", 40),
    ("Pi", 50),
    ("Ei", 60),
];

/// The canonical text of `text`, or `None` when it is not a quantity or is too large for this
/// port.
#[must_use]
pub fn canonical(text: &str) -> Option<String> {
    if text == "0" {
        return Some(text.to_owned());
    }
    let parsed = Parsed::new(text)?;
    if parsed.keeps_text() {
        return Some(text.to_owned());
    }
    parsed.amount()?.canonical(parsed.format)
}

struct Parsed<'a> {
    negative: bool,
    num: &'a str,
    denom: &'a str,
    format: Format,
    /// The power of 10, or of 2 for [`Format::BinarySi`], of the suffix.
    exponent: i32,
}

impl<'a> Parsed<'a> {
    fn new(text: &'a str) -> Option<Self> {
        if text.is_empty() {
            return None;
        }
        let negative = text.starts_with('-');
        let rest = text.strip_prefix(['-', '+']).unwrap_or(text);
        let (num, rest) = split_digits(rest);
        let (denom, suffix) = rest.strip_prefix('.').map_or(("", rest), split_digits);
        if num.is_empty() && denom.is_empty() {
            return None;
        }
        // Go strips the leading zeros before its fast path, but keeps the text as written.
        let num = num.trim_start_matches('0');
        let num = if num.is_empty() { "0" } else { num };
        let (format, exponent) = interpret(suffix)?;
        Some(Self {
            negative,
            num,
            denom,
            format,
            exponent,
        })
    }

    /// Whether Go keeps the text as written: it fits Go's fast path and is already canonical.
    fn keeps_text(&self) -> bool {
        let digits = self.num.len() + self.denom.len();
        match self.format {
            Format::BinarySi => {
                self.denom.is_empty()
                    && usize::try_from(self.exponent).is_ok_and(|e| digits + e * 3 / 10 < 15)
                    && self.num.parse::<i64>().is_ok_and(|value| {
                        value.checked_mul(1 << self.exponent).is_some() && value & 7 != 0
                    })
            }
            Format::DecimalExponent | Format::DecimalSi => {
                let shifted = [self.num, self.denom].concat();
                digits <= 18
                    && i64::try_from(self.denom.len()).is_ok_and(|denom| {
                        let scale = i64::from(self.exponent) - denom;
                        scale >= -9 && scale % 3 == 0
                    })
                    && !shifted.ends_with("000")
                    && !shifted.starts_with('0')
            }
        }
    }

    fn amount(&self) -> Option<Amount> {
        let digits: i128 = [self.num, self.denom].concat().parse().ok()?;
        let mut amount = Amount {
            mantissa: if self.negative { -digits } else { digits },
            exponent: -i32::try_from(self.denom.len()).ok()?,
        };
        match self.format {
            Format::BinarySi => {
                let shift = u32::try_from(self.exponent).ok()?;
                amount.mantissa = amount.mantissa.checked_mul(1_i128.checked_shl(shift)?)?;
            }
            Format::DecimalExponent | Format::DecimalSi => {
                amount.exponent = amount.exponent.checked_add(self.exponent)?;
            }
        }
        let amount = amount.round_up_to_nano();
        if self.format == Format::BinarySi && amount.above_int64() {
            // Go caps a binary quantity at the largest int64.
            return Some(Amount {
                mantissa: amount.mantissa.signum() * i128::from(i64::MAX),
                exponent: 0,
            });
        }
        Some(amount)
    }
}

fn split_digits(text: &str) -> (&str, &str) {
    text.split_at(
        text.find(|c: char| !c.is_ascii_digit())
            .unwrap_or(text.len()),
    )
}

fn interpret(suffix: &str) -> Option<(Format, i32)> {
    if let Some((_, exponent)) = DECIMAL.iter().find(|(s, _)| *s == suffix) {
        return Some((Format::DecimalSi, *exponent));
    }
    if let Some((_, exponent)) = BINARY.iter().find(|(s, _)| *s == suffix) {
        return Some((Format::BinarySi, i32::try_from(*exponent).ok()?));
    }
    let exponent = suffix.strip_prefix(['e', 'E'])?;
    let digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((Format::DecimalExponent, exponent.parse().ok()?))
}

/// The value of a quantity, as `resource.Quantity` holds it: rounded up to a nano, a binary
/// quantity capped at the largest int64, and the format of its suffix.
///
/// Two quantities are equal when their values are, as Go's `Cmp` compares them: `250m` is `0.25`.
#[derive(Debug, Clone, Copy)]
pub struct Quantity {
    amount: Amount,
    format: Format,
}

impl Quantity {
    /// The value of `text`, or `None` when it is not a quantity or is too large for this port.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let parsed = Parsed::new(text)?;
        Some(Self {
            amount: parsed.amount()?,
            format: parsed.format,
        })
    }

    /// Whether it is above zero.
    #[must_use]
    pub const fn is_positive(&self) -> bool {
        self.amount.mantissa > 0
    }

    /// The value in units of `10^exponent`, rounded up away from zero, as Go's `ScaledValue`
    /// gives it: `1.5Gi` at `6` is `1611`. `None` when it is too large for this port.
    #[must_use]
    pub fn scaled_value(&self, exponent: i32) -> Option<i128> {
        let Amount {
            mantissa,
            exponent: own,
        } = self.amount;
        let power = own.checked_sub(exponent)?;
        if power >= 0 {
            return mantissa.checked_mul(10_i128.checked_pow(u32::try_from(power).ok()?)?);
        }
        let divisor = 10_i128.checked_pow(power.unsigned_abs())?;
        Some(mantissa / divisor + (mantissa % divisor).signum())
    }

    /// The sum, as Go's `Add` gives it: a zero takes the format of what is added to it. `None`
    /// when it is too large for this port.
    #[must_use]
    pub fn checked_add(self, other: Self) -> Option<Self> {
        let exponent = self.amount.exponent.min(other.amount.exponent);
        let mantissa = self
            .amount
            .scaled(exponent)?
            .checked_add(other.amount.scaled(exponent)?)?;
        let format = if self.amount.mantissa == 0 {
            other.format
        } else {
            self.format
        };
        Some(Self {
            amount: Amount { mantissa, exponent },
            format,
        })
    }
}

impl PartialEq for Quantity {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Quantity {}

impl PartialOrd for Quantity {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Quantity {
    fn cmp(&self, other: &Self) -> Ordering {
        let (a, b) = (self.amount, other.amount);
        a.mantissa.signum().cmp(&b.mantissa.signum()).then_with(|| {
            let magnitude = a.magnitude_cmp(b);
            if a.mantissa < 0 {
                magnitude.reverse()
            } else {
                magnitude
            }
        })
    }
}

/// The canonical text, as Go's `String` writes a quantity it computed.
impl fmt::Display for Quantity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.amount.canonical(self.format) {
            Some(text) => f.write_str(&text),
            None => write!(f, "{}e{}", self.amount.mantissa, self.amount.exponent),
        }
    }
}

/// `mantissa × 10^exponent`.
#[derive(Debug, Clone, Copy)]
struct Amount {
    mantissa: i128,
    exponent: i32,
}

impl Amount {
    /// The mantissa for the smaller `exponent`.
    fn scaled(self, exponent: i32) -> Option<i128> {
        let power = u32::try_from(self.exponent.checked_sub(exponent)?).ok()?;
        self.mantissa.checked_mul(10_i128.checked_pow(power)?)
    }

    /// Compares the magnitudes, digit by digit, so that no exponent overflows.
    fn magnitude_cmp(self, other: Self) -> Ordering {
        let digits = |a: Self| {
            let text = a.mantissa.unsigned_abs().to_string();
            // The value is 0.<text> × 10^order; zeros at the end do not change it.
            let order = i64::from(a.exponent) + i64::try_from(text.len()).unwrap_or(i64::MAX);
            (text.trim_end_matches('0').to_owned(), order)
        };
        if self.mantissa == 0 || other.mantissa == 0 {
            return self
                .mantissa
                .unsigned_abs()
                .cmp(&other.mantissa.unsigned_abs());
        }
        let ((a, a_order), (b, b_order)) = (digits(self), digits(other));
        let len = a.len().max(b.len());
        let pad = |s: &str| {
            s.bytes()
                .chain(std::iter::repeat(b'0'))
                .take(len)
                .collect::<Vec<u8>>()
        };
        a_order.cmp(&b_order).then_with(|| pad(&a).cmp(&pad(&b)))
    }

    /// Go rounds a value below a nano up, away from zero, so a request for some resource gets
    /// some.
    fn round_up_to_nano(self) -> Self {
        if self.exponent >= -9 {
            return self;
        }
        let Some(divisor) = u32::try_from(-9 - self.exponent)
            .ok()
            .and_then(|power| 10_i128.checked_pow(power))
        else {
            return Self {
                mantissa: self.mantissa.signum(),
                exponent: -9,
            };
        };
        let rounded = self.mantissa / divisor + (self.mantissa % divisor).signum();
        Self {
            mantissa: rounded,
            exponent: -9,
        }
    }

    /// Whether the magnitude is above the largest int64.
    fn above_int64(&self) -> bool {
        let max = i128::from(i64::MAX);
        let max = max.unsigned_abs();
        let magnitude = self.mantissa.unsigned_abs();
        let power = self.exponent.unsigned_abs();
        if self.exponent >= 0 {
            10_u128
                .checked_pow(power)
                .and_then(|scale| magnitude.checked_mul(scale))
                .is_none_or(|value| value > max)
        } else {
            10_u128
                .checked_pow(power)
                .and_then(|scale| max.checked_mul(scale))
                .is_some_and(|limit| magnitude > limit)
        }
    }

    fn integer(&self) -> Option<i128> {
        if self.exponent >= 0 {
            return self
                .mantissa
                .checked_mul(10_i128.checked_pow(u32::try_from(self.exponent).ok()?)?);
        }
        let divisor = 10_i128.checked_pow(u32::try_from(-self.exponent).ok()?)?;
        (self.mantissa % divisor == 0).then_some(self.mantissa / divisor)
    }

    fn canonical(self, format: Format) -> Option<String> {
        if self.mantissa == 0 {
            return Some("0".to_owned());
        }
        if format == Format::BinarySi
            && let Some(value) = self.integer().filter(|value| value.unsigned_abs() >= 1024)
        {
            let mut value = value;
            let mut power = 0;
            while value % 1024 == 0 && power < 60 {
                value /= 1024;
                power += 10;
            }
            let suffix = BINARY
                .iter()
                .find(|(_, p)| *p == power)
                .map_or("", |(s, _)| *s);
            return Some(format!("{value}{suffix}"));
        }
        let (mut mantissa, mut exponent) = (self.mantissa, self.exponent);
        while mantissa % 10 == 0 {
            mantissa /= 10;
            exponent = exponent.checked_add(1)?;
        }
        while exponent.rem_euclid(3) != 0 {
            mantissa = mantissa.checked_mul(10)?;
            exponent -= 1;
        }
        let suffix = match format {
            Format::DecimalExponent if exponent == 0 => String::new(),
            Format::DecimalExponent => format!("e{exponent}"),
            Format::BinarySi | Format::DecimalSi => {
                DECIMAL.iter().find(|(_, e)| *e == exponent)?.0.to_owned()
            }
        };
        Some(format!("{mantissa}{suffix}"))
    }
}

#[cfg(test)]
mod tests {
    use super::{Quantity, canonical};

    fn q(text: &str) -> Quantity {
        Quantity::parse(text).unwrap()
    }

    /// `resource.Quantity` of apimachinery v0.37.2: `Cmp`, `Sign` and the `String` of a sum.
    #[test]
    fn sums_and_compares_as_go_does() {
        assert_eq!(q("250m"), q("0.25"));
        assert_eq!(q("1Gi"), q("1024Mi"));
        assert_eq!(q("1"), q("1000m"));
        assert_eq!(q("1e3"), q("1k"));
        assert!(q("1100m") > q("1"));
        assert!(q("1Mi") > q("1M"));
        assert!(q("-1") < q("0"));
        assert!(q("-2") < q("-1"));
        assert!(q("1E") > q("999P"));
        assert!(q("1n") < q("2n"));
        assert!(q("1n") > q("0"));
        assert!(q("10m").is_positive());
        assert!(!q("0").is_positive());
        assert!(!q("-1m").is_positive());
        let sum = |texts: &[&str]| {
            texts
                .iter()
                .map(|t| q(t))
                .try_fold(q("0"), Quantity::checked_add)
                .unwrap()
                .to_string()
        };
        // The output of `Add` on a zero `Quantity{}`, then `String`.
        assert_eq!(sum(&["5m", "1"]), "1005m");
        assert_eq!(sum(&["1", "100m"]), "1100m");
        assert_eq!(sum(&["8Mi", "32Mi"]), "40Mi");
        assert_eq!(sum(&["16Mi", "8Mi"]), "24Mi");
        assert_eq!(sum(&["1000m"]), "1");
        assert_eq!(sum(&["512Mi", "512Mi"]), "1Gi");
        assert_eq!(sum(&["100m", "1Gi"]), "1073741824100m");
        assert_eq!(q("2").checked_add(q("2")), Some(q("4")));
        assert_eq!(q("1.5Gi").scaled_value(0), Some(1_610_612_736));
        assert_eq!(q("250m").scaled_value(-3), Some(250));
        assert_eq!(q("1500u").scaled_value(-3), Some(2));
        assert_eq!(q("2k").scaled_value(-3), Some(2_000_000));
    }

    /// The output of `resource.MustParse(in).String()` with apimachinery v0.37.2.
    #[test]
    fn writes_quantities_as_go_does() {
        for (text, want) in [
            ("0", "0"),
            ("0.5", "500m"),
            ("1", "1"),
            ("1000m", "1"),
            ("100m", "100m"),
            ("1Gi", "1Gi"),
            ("104Mi", "104Mi"),
            ("1024Mi", "1Gi"),
            ("1536Mi", "1536Mi"),
            ("1023Ki", "1023Ki"),
            ("1024", "1024"),
            ("1500000000", "1500M"),
            ("1.5Gi", "1536Mi"),
            ("0.5Gi", "512Mi"),
            ("2k", "2k"),
            ("2000", "2k"),
            ("1e3", "1e3"),
            ("1E3", "1E3"),
            ("12e2", "1200"),
            ("1.5", "1500m"),
            ("0.0001", "100u"),
            ("100u", "100u"),
            ("1n", "1n"),
            ("0.5m", "500u"),
            ("-1", "-1"),
            ("-500m", "-500m"),
            ("5Gi", "5Gi"),
            ("01", "01"),
            ("0001m", "0001m"),
            ("010Mi", "010Mi"),
            ("000", "0"),
            ("7Ei", "7Ei"),
            ("8Ei", "9223372036854775807"),
            ("9Ei", "9223372036854775807"),
            ("-9Ei", "-9223372036854775807"),
            ("3G", "3G"),
            ("1000k", "1M"),
            ("1000000", "1M"),
            ("0.1Ki", "102400m"),
            ("10e-3", "10e-3"),
            ("1Ei", "1Ei"),
            ("1Mi", "1Mi"),
            ("512", "512"),
            ("+1", "+1"),
            (".5", "500m"),
            ("5.", "5."),
            ("2Ti", "2Ti"),
        ] {
            assert_eq!(canonical(text).as_deref(), Some(want), "{text}");
        }
        // A binary quantity at i128::MIN is capped like any other.
        assert_eq!(
            canonical("-166153499473114484112975882535043072Ki").as_deref(),
            Some("-9223372036854775807")
        );
        for text in ["abc", "1.2.3", "", "Pi", ".Pi", "-Ki", ".", "10e2147483647"] {
            assert_eq!(canonical(text), None, "{text}");
        }
    }
}
