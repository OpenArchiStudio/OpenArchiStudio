//! Linear part of an object transform, shared by placement comparisons
//! during import and by the native object evaluator.

type Point = [f64; 3];

#[derive(Clone, Copy)]
pub struct Axis(Point);

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Axis {
    pub fn new(axis: Point) -> Result<Self, String> {
        let length = dot(axis, axis).sqrt();
        if !length.is_finite() || length < 1e-10 {
            return Err("a transform requires a finite nonzero axis".into());
        }
        Ok(Self(axis.map(|v| v * (1. / length))))
    }

    /// Right-handed turn about this axis, in degrees.
    pub fn turn(self, degrees: f64) -> impl Fn(Point) -> Point {
        let (s, c) = degrees.rem_euclid(360.).to_radians().sin_cos();
        let a = self.0;
        move |v| {
            let along = dot(a, v) * (1. - c);
            let cross = [a[1] * v[2] - a[2] * v[1], a[2] * v[0] - a[0] * v[2], a[0] * v[1] - a[1] * v[0]];
            std::array::from_fn(|i| v[i] * c + cross[i] * s + a[i] * along)
        }
    }

    /// Stretch along this axis only. Negative factors reflect the frame.
    pub fn scale(self, by: f64) -> Result<impl Fn(Point) -> Point, String> {
        if !(1e-9..=1e9).contains(&by.abs()) {
            return Err(format!("a transform scales by {by}"));
        }
        let a = self.0;
        Ok(move |v| {
            let along = dot(a, v) * (by - 1.);
            std::array::from_fn(|i| v[i] + a[i] * along)
        })
    }
}
