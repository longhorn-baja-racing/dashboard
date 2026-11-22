//! Number formatting that matches C/Python `%g`, `%.9g` and `repr`, so CSV
//! exports equal the reference decoder's byte for byte.

/// C-style `%.{prec}g`.
pub fn fmt_g(x: f64, prec: usize) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let p = prec.max(1);
    if x == 0.0 {
        return if x.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    let e_form = format!("{:.*e}", p - 1, x);
    let (mantissa, exp) = e_form.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    if exp < -4 || exp >= p as i32 {
        let m = strip_zeros(mantissa);
        let sign = if exp < 0 { '-' } else { '+' };
        format!("{m}e{sign}{:02}", exp.abs())
    } else {
        let decimals = (p as i32 - 1 - exp).max(0) as usize;
        strip_zeros(&format!("{:.*}", decimals, x)).to_string()
    }
}

fn strip_zeros(s: &str) -> &str {
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.')
    } else {
        s
    }
}

/// Python `repr(float)` for the non-finite values the CSV writes as text.
pub fn py_repr_nonfinite(x: f64) -> String {
    if x.is_nan() {
        "nan".into()
    } else if x > 0.0 {
        "inf".into()
    } else {
        "-inf".into()
    }
}

/// Shortest decimal (6 to 9 significant digits) that reads back as the same f32.
pub fn csv_f32(bits: u32) -> String {
    let x = f32::from_bits(bits) as f64;
    if !x.is_finite() {
        return py_repr_nonfinite(x);
    }
    for prec in 6..10 {
        let text = fmt_g(x, prec);
        if text.parse::<f64>().map(|v| (v as f32).to_bits()) == Ok(bits) {
            return text;
        }
    }
    fmt_g(x, 9)
}

/// Exact decimal seconds of a microsecond count.
pub fn csv_time(t_us: u64) -> String {
    format!("{}.{:06}", t_us / 1_000_000, t_us % 1_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_c_printf() {
        assert_eq!(fmt_g(0.0001, 6), "0.0001");
        assert_eq!(fmt_g(0.00001, 6), "1e-05");
        assert_eq!(fmt_g(123456.0, 6), "123456");
        assert_eq!(fmt_g(1234567.0, 6), "1.23457e+06");
        assert_eq!(fmt_g(-9.80665, 9), "-9.80665");
        assert_eq!(fmt_g(0.1f32 as f64, 9), "0.100000001");
        assert_eq!(fmt_g(1e100, 9), "1e+100");
        assert_eq!(fmt_g(2.5, 1), "2");
        assert_eq!(csv_f32(0.1f32.to_bits()), "0.1");
        assert_eq!(csv_f32(f32::NAN.to_bits()), "nan");
        assert_eq!(csv_time(1_500_000), "1.500000");
    }
}
