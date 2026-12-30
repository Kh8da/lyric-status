//! Rectangles. Pure arithmetic, no Windows calls.

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub struct Rect {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl Rect {
    pub const fn new(l: i32, t: i32, r: i32, b: i32) -> Self {
        Self { l, t, r, b }
    }
    pub const fn xywh(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { l: x, t: y, r: x + w, b: y + h }
    }
    pub fn w(&self) -> i32 {
        self.r - self.l
    }
    pub fn h(&self) -> i32 {
        self.b - self.t
    }
    pub fn empty(&self) -> bool {
        self.r <= self.l || self.b <= self.t
    }
    pub fn has(&self, p: (i32, i32)) -> bool {
        p.0 >= self.l && p.0 < self.r && p.1 >= self.t && p.1 < self.b
    }
    pub fn grow(&self, n: i32) -> Self {
        Self { l: self.l - n, t: self.t - n, r: self.r + n, b: self.b + n }
    }
    pub fn shift(&self, dx: i32, dy: i32) -> Self {
        Self { l: self.l + dx, t: self.t + dy, r: self.r + dx, b: self.b + dy }
    }
    pub fn and(&self, o: &Rect) -> Self {
        Self { l: self.l.max(o.l), t: self.t.max(o.t), r: self.r.min(o.r), b: self.b.min(o.b) }
    }
    pub fn or(&self, o: &Rect) -> Self {
        if self.empty() {
            return *o;
        }
        if o.empty() {
            return *self;
        }
        Self { l: self.l.min(o.l), t: self.t.min(o.t), r: self.r.max(o.r), b: self.b.max(o.b) }
    }
    pub fn touches(&self, o: &Rect) -> bool {
        !self.and(o).empty()
    }
    /// Moves the rectangle, without resizing it, so it stays inside `o`.
    pub fn keep_in(&self, o: &Rect) -> Self {
        let dx = self.l.min(o.r - self.w()).max(o.l) - self.l;
        let dy = self.t.min(o.b - self.h()).max(o.t) - self.t;
        self.shift(dx, dy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_in_pins_oversized_to_the_top_left() {
        let o = Rect::new(0, 0, 100, 100);
        assert_eq!(Rect::xywh(90, -5, 20, 20).keep_in(&o), Rect::xywh(80, 0, 20, 20));
        assert_eq!(Rect::xywh(50, 50, 200, 20).keep_in(&o), Rect::xywh(0, 50, 200, 20));
    }
}
