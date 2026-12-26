//! Powers, roots, logarithms and what has to do with circles, for [`Decimal`].
//!
//! All of these are series that end when more of them wouldn't change anything. Numbers are made small
//! first, so that this is soon.

use crate::decimal::{DIGITS, Decimal, Error, Result, SURE};

const PI: &str = "3.1415926535897932384626433832795028841971693993751058209749445923";
const LN_10: &str = "2.3025850929940456840179914546843642076011014886287729760333279010";
const LN_2: &str = "0.69314718055994530941723212145817656807550013436025525412068000949";

/// The largest factorial that isn't too large is that of 3248.
const LARGEST_FACTORIAL: i128 = 3248;

/// e^x is too large or too small to be a number for anything beyond this.
const LARGEST_EXPONENT: i64 = 23_100;

/// Angles beyond this have no digits left for where on the circle they are.
const LARGEST_ANGLE: i64 = 25;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Angle {
    #[default]
    Degrees,
    Radians,
}

fn constant(text: &str) -> Result<Decimal> {
    Ok(Decimal::parse(text)?.inexact())
}

pub fn pi() -> Result<Decimal> {
    constant(PI)
}

pub fn e() -> Result<Decimal> {
    exp(&Decimal::one())
}

fn half(number: &Decimal) -> Result<Decimal> {
    number.over(&2.into())
}

/// Results such as 0.4999…9 are 0.5. Something else is as good as never that close to a short number.
fn settled(number: Decimal) -> Decimal {
    let short = number.rounded(SURE);
    match short.digits().len() <= 40 {
        true => short,
        false => number.inexact(),
    }
}

/// Whether adding something still changes a sum
fn matters(term: &Decimal, sum: &Decimal) -> bool {
    !term.is_zero() && sum.magnitude() - term.magnitude() <= DIGITS as i64 + 2
}

/// `x^start / start! ± x^(start + step) / (start + step)! …`, for a `start` of 0 or 1
fn factorials(x: &Decimal, start: i64, step: i64, is_alternating: bool) -> Result<Decimal> {
    let factor = match step {
        1 => x.clone(),
        _ => x.times(x)?,
    };
    let factor = match is_alternating {
        true => factor.negated(),
        false => factor,
    };
    let mut term = match start {
        0 => Decimal::one(),
        _ => x.clone(),
    };
    let mut sum = term.clone();
    let mut n = start;
    while matters(&term, &sum) {
        let next: i64 = (n + 1..=n + step).product();
        term = term.times(&factor)?.over(&next.into())?;
        sum = sum.plus(&term)?;
        n += step;
    }
    Ok(sum)
}

/// `x ± x³ / 3 + x⁵ / 5 …`
fn odd_powers(x: &Decimal, is_alternating: bool) -> Result<Decimal> {
    let square = x.times(x)?;
    let factor = match is_alternating {
        true => square.negated(),
        false => square,
    };
    let (mut power, mut sum) = (x.clone(), x.clone());
    let mut n: i64 = 1;
    loop {
        power = power.times(&factor)?;
        n += 2;
        let term = power.over(&n.into())?;
        if !matters(&term, &sum) {
            return Ok(sum);
        }
        sum = sum.plus(&term)?;
    }
}

pub fn exp(x: &Decimal) -> Result<Decimal> {
    if x.abs().compare(&LARGEST_EXPONENT.into()).is_gt() {
        return match x.is_negative() {
            true => Ok(Decimal::zero().inexact()),
            false => Err(Error::Overflow),
        };
    }
    let ln_10 = constant(LN_10)?;
    let tens = x.over(&ln_10)?.nearest();
    let rest = x.minus(&tens.times(&ln_10)?)?;
    let shift = tens.to_whole().unwrap_or(0) as i64;
    Ok(settled(factorials(&rest, 0, 1, false)?.scaled(shift)?))
}

pub fn ln(x: &Decimal) -> Result<Decimal> {
    if x.is_zero() || x.is_negative() {
        return Err(Error::NotReal);
    }
    let one = Decimal::one();
    let above = x.minus(&one)?;
    if above.magnitude() < -1 || above.is_zero() {
        // ln x = 2 artanh((x − 1) ÷ (x + 1)). This keeps all digits of what is close to 0.
        let part = above.over(&x.plus(&one)?)?;
        return Ok(settled(odd_powers(&part, false)?.times(&2.into())?));
    }
    let magnitude = x.magnitude();
    let front = x.scaled(-magnitude)?.exact();
    let mut result = Decimal::from_f64(front.to_f64().ln())?;
    // Halley's method has three times as many digits after each step, and starts with 16.
    for _ in 0..2 {
        let power = factorials(&result, 0, 1, false)?.exact();
        // The difference is small, but not only what was rounded.
        let step = front.minus(&power)?.over(&front.plus(&power)?)?;
        result = result.plus(&step.times(&2.into())?)?;
    }
    let tens = constant(LN_10)?.times(&magnitude.into())?;
    Ok(settled(result.plus(&tens)?))
}

pub fn log10(x: &Decimal) -> Result<Decimal> {
    if x.digits() == [1] && !x.is_negative() {
        return Ok(x.magnitude().into());
    }
    Ok(settled(ln(x)?.over(&constant(LN_10)?)?))
}

pub fn log2(x: &Decimal) -> Result<Decimal> {
    Ok(settled(ln(x)?.over(&constant(LN_2)?)?))
}

pub fn sqrt(x: &Decimal) -> Result<Decimal> {
    if x.is_negative() {
        return Err(Error::NotReal);
    }
    if x.is_zero() {
        return Ok(Decimal::zero());
    }
    let shift = x.magnitude().div_euclid(2);
    let front = x.scaled(-2 * shift)?;
    let mut root = Decimal::from_f64(front.to_f64().sqrt())?;
    // Each step has twice as many digits.
    for _ in 0..3 {
        root = half(&root.plus(&front.over(&root)?)?)?;
    }
    Ok(settled(root.scaled(shift)?))
}

/// The number of which the `index`th power is `x`
pub fn root(index: &Decimal, x: &Decimal) -> Result<Decimal> {
    if index.is_zero() {
        return Err(Error::DivisionByZero);
    }
    if index.is_negative() {
        return Decimal::one().over(&root(&index.negated(), x)?);
    }
    if *index == Decimal::from(2) {
        return sqrt(x);
    }
    let is_odd = index.to_whole().is_some_and(|n| n % 2 != 0);
    match (x.is_zero(), x.is_negative()) {
        (true, _) => Ok(Decimal::zero()),
        (_, true) if is_odd => Ok(root(index, &x.abs())?.negated()),
        (_, true) => Err(Error::NotReal),
        _ => exp(&ln(x)?.over(index)?),
    }
}

pub fn power(base: &Decimal, exponent: &Decimal) -> Result<Decimal> {
    if exponent.is_zero() || *base == Decimal::one() {
        return Ok(Decimal::one());
    }
    if base.is_zero() {
        return match exponent.is_negative() {
            true => Err(Error::DivisionByZero),
            false => Ok(Decimal::zero()),
        };
    }
    let Some(count) = exponent.to_whole() else {
        // All whole numbers that are that large are even.
        if base.is_negative() && !exponent.is_whole() {
            return Err(Error::NotReal);
        }
        return exp(&ln(&base.abs())?.times(exponent)?);
    };
    if count < 0 {
        return match whole_power(base, count.unsigned_abs()) {
            Ok(power) if power.is_zero() => Err(Error::Overflow),
            Ok(power) => Decimal::one().over(&power),
            // It is one of a number that is too large.
            Err(Error::Overflow) => Ok(Decimal::zero().inexact()),
            Err(error) => Err(error),
        };
    }
    whole_power(base, count.unsigned_abs())
}

/// By squaring, so that even large exponents only take a few steps
fn whole_power(base: &Decimal, mut count: u128) -> Result<Decimal> {
    let mut result = Decimal::one();
    let mut square = base.clone();
    loop {
        if count & 1 == 1 {
            result = result.times(&square)?;
        }
        count >>= 1;
        if count == 0 {
            return Ok(result);
        }
        square = square.times(&square)?;
    }
}

pub fn factorial(x: &Decimal) -> Result<Decimal> {
    if x.is_negative() || !x.is_whole() {
        return Err(Error::NotWhole);
    }
    let count = x.to_whole().filter(|n| *n <= LARGEST_FACTORIAL);
    let count = count.ok_or(Error::Overflow)?;
    (2..=count).try_fold(Decimal::one(), |all, n| all.times(&Decimal::from_whole(n)))
}

/// An angle in radians, as sine and cosine
fn sine_and_cosine(x: &Decimal, angle: Angle) -> Result<(Decimal, Decimal)> {
    if x.magnitude() > LARGEST_ANGLE {
        return Err(Error::TooLarge);
    }
    let quarter = match angle {
        Angle::Degrees => 90.into(),
        Angle::Radians => half(&pi()?)?,
    };
    // What is left is at most an eighth of the circle. With degrees, nothing is rounded here, so the sine
    // of 180° is really 0.
    let quarters = x.over(&quarter)?.nearest();
    let rest = to_radians(&x.minus(&quarters.times(&quarter)?)?, angle)?;
    let sine = settled(factorials(&rest, 1, 2, true)?);
    let cosine = settled(factorials(&rest, 0, 2, true)?);
    let turn = quarters.to_whole().unwrap_or(0).rem_euclid(4);
    Ok(match turn {
        0 => (sine, cosine),
        1 => (cosine, sine.negated()),
        2 => (sine.negated(), cosine.negated()),
        _ => (cosine.negated(), sine),
    })
}

fn to_radians(x: &Decimal, angle: Angle) -> Result<Decimal> {
    match angle {
        Angle::Degrees if !x.is_zero() => x.times(&pi()?)?.over(&180.into()),
        _ => Ok(x.clone()),
    }
}

fn from_radians(x: &Decimal, angle: Angle) -> Result<Decimal> {
    Ok(settled(match angle {
        Angle::Degrees => x.times(&180.into())?.over(&pi()?)?,
        Angle::Radians => x.clone(),
    }))
}

pub fn sin(x: &Decimal, angle: Angle) -> Result<Decimal> {
    Ok(sine_and_cosine(x, angle)?.0)
}

pub fn cos(x: &Decimal, angle: Angle) -> Result<Decimal> {
    Ok(sine_and_cosine(x, angle)?.1)
}

pub fn tan(x: &Decimal, angle: Angle) -> Result<Decimal> {
    let (sine, cosine) = sine_and_cosine(x, angle)?;
    if cosine.is_zero() {
        return Err(Error::Undefined);
    }
    Ok(settled(sine.over(&cosine)?))
}

/// In radians
fn arc_tangent(x: &Decimal) -> Result<Decimal> {
    let one = Decimal::one();
    if x.is_negative() {
        return Ok(arc_tangent(&x.negated())?.negated());
    }
    if one.is_less(x) {
        return half(&pi()?)?.minus(&arc_tangent(&one.over(x)?)?);
    }
    // Half the angle has a much smaller tangent.
    let mut part = x.clone();
    for _ in 0..3 {
        let below = one.plus(&sqrt(&one.plus(&part.times(&part)?)?)?)?;
        part = part.over(&below)?;
    }
    odd_powers(&part, true)?.times(&8.into())
}

/// `1 − x²`, with all digits if `x` is close to 1
fn rest_of_square(x: &Decimal) -> Result<Decimal> {
    let one = Decimal::one();
    let rest = one.minus(x)?.times(&one.plus(x)?)?;
    match rest.is_negative() {
        true => Err(Error::NotReal),
        false => Ok(rest),
    }
}

pub fn asin(x: &Decimal, angle: Angle) -> Result<Decimal> {
    let other = sqrt(&rest_of_square(x)?)?;
    let result = match other.is_zero() {
        true if x.is_negative() => half(&pi()?)?.negated(),
        true => half(&pi()?)?,
        false => arc_tangent(&x.over(&other)?)?,
    };
    from_radians(&result, angle)
}

pub fn acos(x: &Decimal, angle: Angle) -> Result<Decimal> {
    rest_of_square(x)?;
    let one = Decimal::one();
    let above = one.plus(x)?;
    let result = match above.is_zero() {
        true => pi()?,
        false => {
            let tangent = sqrt(&one.minus(x)?.over(&above)?)?;
            arc_tangent(&tangent)?.times(&2.into())?
        }
    };
    from_radians(&result, angle)
}

pub fn atan(x: &Decimal, angle: Angle) -> Result<Decimal> {
    from_radians(&arc_tangent(x)?, angle)
}

pub fn sinh(x: &Decimal) -> Result<Decimal> {
    // The two powers would be almost the same.
    if x.magnitude() < 0 {
        return Ok(settled(factorials(x, 1, 2, false)?));
    }
    Ok(settled(half(&exp(x)?.minus(&exp(&x.negated())?)?)?))
}

pub fn cosh(x: &Decimal) -> Result<Decimal> {
    // The larger one of the two powers comes first, so that it says if it is too large.
    let x = x.abs();
    Ok(settled(half(&exp(&x)?.plus(&exp(&x.negated())?)?)?))
}

pub fn tanh(x: &Decimal) -> Result<Decimal> {
    // It is closer to 1 than any number that we have.
    if x.abs().compare(&80.into()).is_gt() {
        let one = Decimal::from(if x.is_negative() { -1 } else { 1 });
        return Ok(one.inexact());
    }
    Ok(settled(sinh(x)?.over(&cosh(x)?)?))
}

pub fn asinh(x: &Decimal) -> Result<Decimal> {
    if x.is_negative() {
        return Ok(asinh(&x.negated())?.negated());
    }
    if x.magnitude() > SURE as i64 {
        // The square of it could be too large, and 1 more doesn't matter.
        return Ok(settled(ln(x)?.plus(&constant(LN_2)?)?));
    }
    let root = sqrt(&x.times(x)?.plus(&Decimal::one())?)?;
    match x.magnitude() < -1 {
        true => atanh(&x.over(&root)?),
        false => ln(&x.plus(&root)?),
    }
}

pub fn acosh(x: &Decimal) -> Result<Decimal> {
    if x.is_less(&Decimal::one()) {
        return Err(Error::NotReal);
    }
    if x.magnitude() > SURE as i64 {
        return asinh(x);
    }
    asinh(&sqrt(&rest_of_square(x).or_else(|_| {
        let one = Decimal::one();
        x.minus(&one)?.times(&x.plus(&one)?)
    })?)?)
}

pub fn atanh(x: &Decimal) -> Result<Decimal> {
    let one = Decimal::one();
    if !x.abs().is_less(&one) {
        return Err(if x.abs() == one {
            Error::Undefined
        } else {
            Error::NotReal
        });
    }
    if x.magnitude() < -1 {
        return Ok(settled(odd_powers(x, false)?));
    }
    half(&ln(&one.plus(x)?.over(&one.minus(x)?)?)?).map(settled)
}

#[cfg(test)]
mod tests {
    use super::Angle::{Degrees, Radians};
    use super::*;

    fn d(text: &str) -> Decimal {
        Decimal::parse(text).unwrap()
    }

    /// More digits are right than are ever shown.
    #[track_caller]
    fn close(a: Result<Decimal>, b: &str) {
        assert_eq!(a.unwrap().rounded(45).plain(), d(b).rounded(45).plain());
    }

    #[test]
    fn exponentials() {
        close(
            e(),
            "2.71828182845904523536028747135266249775724709369995957496696762772",
        );
        close(exp(&d("0")), "1");
        close(
            exp(&d("100")),
            "26881171418161354484126255515800135873611118.773741922415191608615280287",
        );
        close(power(&e().unwrap(), &d("2")).and_then(|x| ln(&x)), "2");
        assert_eq!(exp(&d("23100")), Err(Error::Overflow));
        assert_eq!(exp(&d("-30000")).unwrap(), d("0"));
        assert_eq!(exp(&d("1e5000")), Err(Error::Overflow));
    }

    #[test]
    fn logarithms() {
        close(
            ln(&d("3")),
            "1.09861228866810969139524523692252570464749055782274945173469433363749",
        );
        close(
            ln(&d("1.0001")),
            "0.0000999950003333083353331666809511310634820644010710755126612943216",
        );
        close(ln(&d("1")), "0");
        close(
            ln(&d("0.5")),
            "-0.693147180559945309417232121458176568075500134360255254120680009493",
        );
        close(log10(&d("1e-300")), "-300");
        close(log10(&d("1000")), "3");
        close(
            log10(&d("2")),
            "0.301029995663981195213738894724493026768189881462108541310427461",
        );
        close(log2(&d("8")), "3");
        close(log2(&d("0.125")), "-3");
        close(
            log2(&d("10")),
            "3.32192809488736234787031942948939017586483139302458061205475639581593",
        );
        assert_eq!(ln(&d("0")), Err(Error::NotReal));
        assert_eq!(log10(&d("-10")), Err(Error::NotReal));
    }

    #[test]
    fn roots() {
        let root_of_2 = sqrt(&d("2")).unwrap();
        close(
            Ok(root_of_2.clone()),
            "1.41421356237309504880168872420969807856967187537694807317667973799073",
        );
        assert_eq!(root_of_2.times(&root_of_2).unwrap().rounded(SURE), d("2"));
        for (x, y) in [
            ("4", "2"),
            ("0.25", "0.5"),
            ("1e100", "1e50"),
            (
                "1000",
                "31.622776601683793319988935444327185337195551393252168268575048527",
            ),
            ("0", "0"),
        ] {
            close(sqrt(&d(x)), y);
        }
        close(root(&d("3"), &d("27")), "3");
        close(root(&d("3"), &d("-0.008")), "-0.2");
        close(root(&d("-2"), &d("16")), "0.25");
        close(root(&d("0.5"), &d("3")), "9");
        assert_eq!(sqrt(&d("-1")), Err(Error::NotReal));
        assert_eq!(root(&d("4"), &d("-1")), Err(Error::NotReal));
        assert_eq!(root(&d("0"), &d("5")), Err(Error::DivisionByZero));
    }

    #[test]
    fn powers() {
        close(power(&d("2"), &d("100")), "1267650600228229401496703205376");
        close(power(&d("2"), &d("-3")), "0.125");
        close(power(&d("-2"), &d("3")), "-8");
        close(
            power(&d("1.5"), &d("2.5")),
            "2.75567596063107536047194458404412781596169091573875389448677913815733",
        );
        close(power(&d("4"), &d("0.5")), "2");
        close(power(&d("0"), &d("0")), "1");
        close(power(&d("0"), &d("3")), "0");
        close(power(&d("-1"), &d("1000000000001")), "-1");
        assert_eq!(power(&d("0"), &d("-1")), Err(Error::DivisionByZero));
        assert_eq!(power(&d("-8"), &d("0.5")), Err(Error::NotReal));
    }

    /// None of these may take long.
    #[test]
    fn limits() {
        assert_eq!(power(&d("9"), &d("999999999999")), Err(Error::Overflow));
        assert_eq!(power(&d("9"), &d("1e500")), Err(Error::Overflow));
        assert_eq!(power(&d("0.1"), &d("-1e30")), Err(Error::Overflow));
        assert_eq!(power(&d("9"), &d("-999999999999")).unwrap(), d("0"));
        assert_eq!(power(&d("0.9"), &d("1e30")).unwrap(), d("0"));
        assert_eq!(factorial(&d("3249")), Err(Error::Overflow));
        assert_eq!(factorial(&d("1e900")), Err(Error::Overflow));
        assert_eq!(
            factorial(&d("3248")).unwrap().rounded(20),
            d("1.9736342530860425312e9997")
        );
    }

    #[test]
    fn factorials_of_numbers() {
        close(factorial(&d("0")), "1");
        close(factorial(&d("20")), "2432902008176640000");
        assert_eq!(
            factorial(&d("100")).unwrap().rounded(30),
            d("9.33262154439441526816992388563e157")
        );
        assert_eq!(factorial(&d("-1")), Err(Error::NotWhole));
        assert_eq!(factorial(&d("2.5")), Err(Error::NotWhole));
    }

    #[test]
    fn circles() {
        let degrees = [
            ("0", "0", "1"),
            (
                "30",
                "0.5",
                "0.86602540378443864676372317075293618347140262690519031402790",
            ),
            ("90", "1", "0"),
            ("180", "0", "-1"),
            ("270", "-1", "0"),
            ("-90", "-1", "0"),
            ("360000000180", "0", "-1"),
            (
                "10",
                "0.173648177666930348851716626769314796000375677184069387236241378",
                "0.98480775301220805936674302458952301367064325171984241879002575235",
            ),
        ];
        for (x, sine, cosine) in degrees {
            assert_eq!(
                sin(&d(x), Degrees).unwrap().rounded(40),
                d(sine).rounded(40),
                "{x}"
            );
            assert_eq!(
                cos(&d(x), Degrees).unwrap().rounded(40),
                d(cosine).rounded(40),
                "{x}"
            );
        }
        close(cos(&d("60"), Degrees), "0.5");
        close(tan(&d("45"), Degrees), "1");
        close(tan(&d("-135"), Degrees), "1");
        assert_eq!(tan(&d("90"), Degrees), Err(Error::Undefined));

        close(
            sin(&d("1"), Radians),
            "0.841470984807896506652502321630298999622563060798371065672751709991",
        );
        close(
            cos(&d("1"), Radians),
            "0.540302305868139717400936607442976603732310420617922227670097255381",
        );
        close(
            tan(&d("1"), Radians),
            "1.55740772465490223050697480745836017308725077238152003838394660569886",
        );
        close(sin(&pi().unwrap(), Radians), "0");
        let half = half(&pi().unwrap()).unwrap();
        close(cos(&half, Radians), "0");
        assert_eq!(tan(&half, Radians), Err(Error::Undefined));
        assert_eq!(sin(&d("1e40"), Radians), Err(Error::TooLarge));
    }

    #[test]
    fn and_back() {
        close(asin(&d("0.5"), Degrees), "30");
        close(asin(&d("-1"), Degrees), "-90");
        close(acos(&d("0.5"), Degrees), "60");
        close(acos(&d("-1"), Degrees), "180");
        close(acos(&d("1"), Degrees), "0");
        close(atan(&d("1"), Degrees), "45");
        close(atan(&d("-1"), Degrees), "-45");
        close(
            asin(&d("0.3"), Radians),
            "0.304692654015397507972002961227529166954560031706776387392977948746",
        );
        close(
            atan(&d("2"), Radians),
            "1.10714871779409050301706546017853704007004764540143264667653920743371",
        );
        close(atan(&d("0"), Radians), "0");
        assert_eq!(asin(&d("1.1"), Degrees), Err(Error::NotReal));
        assert_eq!(acos(&d("-1.1"), Degrees), Err(Error::NotReal));
    }

    #[test]
    fn hyperbolas() {
        close(
            sinh(&d("1")),
            "1.17520119364380145688238185059560081515571798133409587022956541301330",
        );
        close(
            cosh(&d("1")),
            "1.54308063481524377847790562075706168260152911236586370473740221471076",
        );
        close(sinh(&d("0")), "0");
        close(tanh(&d("-1000")), "-1");
        close(
            asinh(&d("1")),
            "0.881373587019543025232609324979792309028160328261635410753295608653377",
        );
        close(
            acosh(&d("2")),
            "1.31695789692481670862504634730796844402698197146751647976847225692046",
        );
        close(acosh(&d("1")), "0");
        close(
            atanh(&d("0.5")),
            "0.549306144334054845697622618461262852323745278911374725867347166818747",
        );
        close(sinh(&d("0.01")).and_then(|x| asinh(&x)), "0.01");
        close(asinh(&d("1e-30")), "1e-30");
        close(cosh(&d("5")).and_then(|x| acosh(&x)), "5");
        assert_eq!(atanh(&d("1")), Err(Error::Undefined));
        assert_eq!(acosh(&d("0.5")), Err(Error::NotReal));
        assert_eq!(cosh(&d("-1e10")), Err(Error::Overflow));
    }
}
