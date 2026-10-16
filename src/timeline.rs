use crate::Result;
#[derive(Clone, Copy, Debug)]
pub struct Rate {
    pub num: i64,
    pub den: i64,
}
impl Rate {
    pub fn parse(s: &str) -> Result<Self> {
        let parts: Vec<_> = s.split('/').collect();
        if parts.len() > 2 {
            return Err("fps must be an integer or numerator/denominator".into());
        }
        let num: i64 = parts[0].parse()?;
        let den: i64 = if parts.len() == 2 {
            parts[1].parse()?
        } else {
            1
        };
        if num <= 0
            || den <= 0
            || num > i32::MAX as i64
            || den > i32::MAX as i64
            || num as f64 / den as f64 > 240.
        {
            return Err("fps must be positive, at most 240, with 32-bit components".into());
        }
        Ok(Self { num, den })
    }
    pub fn time(self, n: i64) -> Time {
        Time::new(n as i128 * self.den as i128, self.num as i128)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Time {
    n: i128,
    d: i128,
}
fn gcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a.abs()
}
impl Time {
    pub fn new(n: i128, d: i128) -> Self {
        assert!(d > 0);
        let g = gcd(n, d);
        Self { n: n / g, d: d / g }
    }
    pub fn media(v: i64, s: i64) -> Result<Self> {
        if s <= 0 || s > i32::MAX as i64 {
            return Err("invalid timestamp scale".into());
        }
        Ok(Self::new(v as i128, s as i128))
    }
    pub fn seconds(self) -> f64 {
        self.n as f64 / self.d as f64
    }
    pub fn sub(self, b: Self) -> Result<Self> {
        let g = gcd(self.d, b.d);
        let l = b.d / g;
        let r = self.d / g;
        let n = self
            .n
            .checked_mul(l)
            .and_then(|x| b.n.checked_mul(r).and_then(|y| x.checked_sub(y)))
            .ok_or("timestamp overflow")?;
        Ok(Self::new(
            n,
            self.d.checked_mul(l).ok_or("timestamp overflow")?,
        ))
    }
    pub fn add(self, b: Self) -> Result<Self> {
        self.sub(Self { n: -b.n, d: b.d })
    }
    pub fn cmp(self, b: Self) -> Result<std::cmp::Ordering> {
        let g = gcd(self.d, b.d);
        Ok(self
            .n
            .checked_mul(b.d / g)
            .ok_or("timestamp overflow")?
            .cmp(&b.n.checked_mul(self.d / g).ok_or("timestamp overflow")?))
    }
}
pub struct Timeline {
    pub next: i64,
    pub rate: Rate,
}
impl Timeline {
    pub fn interval(&mut self, left: Time, right: Time) -> Result<Vec<(i64, Option<f32>)>> {
        let length = right.sub(left)?;
        if length.seconds() <= 0. || length.seconds() > 10. {
            return Err("non-increasing timestamps or source gap over 10 seconds".into());
        }
        let mut plan = vec![];
        while self.rate.time(self.next).cmp(right)?.is_lt() {
            let time = self.rate.time(self.next);
            if time.cmp(left)?.is_lt() {
                return Err("source timeline moved backwards".into());
            }
            if plan.len() == 16 {
                return Err("source gap requires over 16 output frames".into());
            }
            let phase = if time == left {
                None
            } else {
                Some((time.sub(left)?.seconds() / length.seconds()) as f32)
            };
            plan.push((
                self.next,
                phase.map(|p| p.clamp(f32::from_bits(1), f32::from_bits(1.0f32.to_bits() - 1))),
            ));
            self.next += 1;
        }
        Ok(plan)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rates_and_phases() {
        for source in [24, 25, 30, 50] {
            let mut t = Timeline {
                next: 0,
                rate: Rate::parse("60").unwrap(),
            };
            let mut copied = 0;
            for n in 0..source {
                for (_, p) in t
                    .interval(Time::new(n, source), Time::new(n + 1, source))
                    .unwrap()
                {
                    if let Some(phase) = p {
                        assert!((0.0..1.0).contains(&phase));
                    } else {
                        copied += 1;
                    }
                }
            }
            assert_eq!(t.next, 60);
            assert_eq!(copied, gcd(source, 60) as usize);
        }
    }
    #[test]
    fn fractional_no_drift() {
        let source = Rate::parse("24000/1001").unwrap();
        let mut t = Timeline {
            next: 0,
            rate: Rate::parse("60000/1001").unwrap(),
        };
        for n in 0..24000 {
            t.interval(source.time(n), source.time(n + 1)).unwrap();
        }
        assert_eq!(t.next, 60000);
    }
    #[test]
    fn invalid_and_vfr() {
        for s in ["0", "1/0", "-1", "241", "1/2/3"] {
            assert!(Rate::parse(s).is_err())
        }
        let mut t = Timeline {
            next: 0,
            rate: Rate::parse("60").unwrap(),
        };
        assert_eq!(
            t.interval(Time::new(0, 1), Time::new(1, 24)).unwrap().len(),
            3
        );
        assert!(t.interval(Time::new(1, 24), Time::new(1, 24)).is_err());
    }
}
