//! Animation curves. Every window animates its own position; windows that start together move as one strip.

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    Linear,
    EaseOut,
    EaseInOut,
    /// A physical spring. It continues the speed a swipe was released with and sets its own duration.
    Spring {
        damping: f64,
        stiffness: f64,
    },
}

impl Curve {
    /// `linear`, `easeout`, `easeinout` or `spring:<damping ratio>,<stiffness>`.
    pub fn parse(text: &str) -> Result<Curve, String> {
        match text {
            "linear" => return Ok(Curve::Linear),
            "easeout" => return Ok(Curve::EaseOut),
            "easeinout" => return Ok(Curve::EaseInOut),
            _ => {}
        }
        let parts = text.strip_prefix("spring:").and_then(|r| r.split_once(','));
        let numbers = parts.and_then(|(d, s)| Some((d.trim().parse::<f64>().ok()?, s.trim().parse::<f64>().ok()?)));
        match numbers {
            Some((damping, stiffness)) if (0.1..=10.0).contains(&damping) && (1.0..=10000.0).contains(&stiffness) => {
                Ok(Curve::Spring { damping, stiffness })
            }
            Some(_) => Err(format!("curve `{text}`: damping must be 0.1 to 10 and stiffness 1 to 10000")),
            None => {
                Err(format!("unknown curve `{text}`; use linear, easeout, easeinout or spring:<damping>,<stiffness>"))
            }
        }
    }
}

/// As [`Curve::parse`] reads it.
impl std::fmt::Display for Curve {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Curve::Linear => f.write_str("linear"),
            Curve::EaseOut => f.write_str("easeout"),
            Curve::EaseInOut => f.write_str("easeinout"),
            Curve::Spring { damping, stiffness } => write!(f, "spring:{damping},{stiffness}"),
        }
    }
}

/// One animated coordinate.
#[derive(Clone, Copy, Debug)]
pub struct Motion {
    from: f64,
    to: f64,
    velocity: f64,
    start: f64,
    duration: f64,
    curve: Curve,
}

const REST_DISTANCE: f64 = 0.5;

impl Motion {
    pub fn new(from: f64, to: f64, velocity: f64, start: f64, duration: f64, curve: Curve) -> Self {
        Motion { from, to, velocity, start, duration, curve }
    }

    /// Standing still at `at`.
    pub fn rest(at: f64, now: f64) -> Self {
        Motion::new(at, at, 0.0, now, 0.0, Curve::Linear)
    }

    pub fn target(&self) -> f64 {
        self.to
    }

    /// Position and velocity at `now`.
    pub fn sample(&self, now: f64) -> (f64, f64) {
        let t = (now - self.start).max(0.0);
        let span = self.to - self.from;
        if let Curve::Spring { damping, stiffness } = self.curve {
            let (x, v) = spring(self.from - self.to, self.velocity, damping, stiffness.sqrt(), t);
            return (self.to + x, v);
        }
        if self.duration <= 0.0 || t >= self.duration {
            return (self.to, 0.0);
        }
        let p = t / self.duration;
        let (value, slope) = match self.curve {
            Curve::EaseOut => (1.0 - (1.0 - p).powi(3), 3.0 * (1.0 - p).powi(2)),
            Curve::EaseInOut => (p * p * (3.0 - 2.0 * p), 6.0 * p * (1.0 - p)),
            _ => (p, 1.0),
        };
        (self.from + span * value, span * slope / self.duration)
    }

    pub fn done(&self, now: f64) -> bool {
        match self.curve {
            Curve::Spring { stiffness, .. } => {
                let (x, v) = self.sample(now);
                // Also bounds an underdamped spring that is merely crossing its target.
                (x - self.to).abs() < REST_DISTANCE && v.abs() / stiffness.sqrt() < REST_DISTANCE
            }
            _ => now - self.start >= self.duration,
        }
    }
}

/// Displacement and velocity of a damped harmonic oscillator, in closed form.
fn spring(x0: f64, v0: f64, z: f64, w: f64, t: f64) -> (f64, f64) {
    if (z - 1.0).abs() < 1e-4 {
        let b = v0 + w * x0;
        let e = (-w * t).exp();
        return ((x0 + b * t) * e, (b - w * (x0 + b * t)) * e);
    }
    if z < 1.0 {
        let wd = w * (1.0 - z * z).sqrt();
        let b = (v0 + z * w * x0) / wd;
        let e = (-z * w * t).exp();
        let (s, c) = (wd * t).sin_cos();
        let x = e * (x0 * c + b * s);
        return (x, -z * w * x + e * wd * (b * c - x0 * s));
    }
    let r = w * (z * z - 1.0).sqrt();
    let (r1, r2) = (-z * w + r, -z * w - r);
    let c2 = (v0 - r1 * x0) / (r2 - r1);
    let c1 = x0 - c2;
    let (e1, e2) = ((r1 * t).exp(), (r2 * t).exp());
    (c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
}
