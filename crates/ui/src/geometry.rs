/// A point in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// An axis-aligned rectangle in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w: w.max(0.0), h: h.max(0.0) }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn contains(&self, point: Point) -> bool {
        point.x >= self.x && point.x < self.right() && point.y >= self.y && point.y < self.bottom()
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }

    /// Shrinks the rectangle by `amount` on every side.
    pub fn inset(&self, amount: f32) -> Rect {
        Rect::new(self.x + amount, self.y + amount, self.w - 2.0 * amount, self.h - 2.0 * amount)
    }

    pub fn intersect(&self, other: &Rect) -> Rect {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        Rect::new(x, y, self.right().min(other.right()) - x, self.bottom().min(other.bottom()) - y)
    }

    /// Cuts `amount` off the top and returns it; `self` keeps the rest.
    pub fn take_top(&mut self, amount: f32) -> Rect {
        let amount = amount.min(self.h);
        let taken = Rect::new(self.x, self.y, self.w, amount);
        self.y += amount;
        self.h -= amount;
        taken
    }

    pub fn take_bottom(&mut self, amount: f32) -> Rect {
        let amount = amount.min(self.h);
        self.h -= amount;
        Rect::new(self.x, self.bottom(), self.w, amount)
    }

    pub fn take_left(&mut self, amount: f32) -> Rect {
        let amount = amount.min(self.w);
        let taken = Rect::new(self.x, self.y, amount, self.h);
        self.x += amount;
        self.w -= amount;
        taken
    }

    pub fn take_right(&mut self, amount: f32) -> Rect {
        let amount = amount.min(self.w);
        self.w -= amount;
        Rect::new(self.right(), self.y, amount, self.h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn take_operations_partition_the_rect() {
        let mut rect = Rect::new(0.0, 0.0, 100.0, 80.0);
        let top = rect.take_top(10.0);
        let bottom = rect.take_bottom(20.0);
        let left = rect.take_left(30.0);
        let right = rect.take_right(5.0);
        assert_eq!(top, Rect::new(0.0, 0.0, 100.0, 10.0));
        assert_eq!(bottom, Rect::new(0.0, 60.0, 100.0, 20.0));
        assert_eq!(left, Rect::new(0.0, 10.0, 30.0, 50.0));
        assert_eq!(right, Rect::new(95.0, 10.0, 5.0, 50.0));
        assert_eq!(rect, Rect::new(30.0, 10.0, 65.0, 50.0));
    }

    #[test]
    fn contains_and_intersect() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        assert!(a.contains(Point::new(9.9, 0.0)));
        assert!(!a.contains(Point::new(10.0, 5.0)));
        assert_eq!(a.intersect(&Rect::new(5.0, 5.0, 10.0, 10.0)), Rect::new(5.0, 5.0, 5.0, 5.0));
        assert!(a.intersect(&Rect::new(20.0, 0.0, 5.0, 5.0)).is_empty());
    }
}
