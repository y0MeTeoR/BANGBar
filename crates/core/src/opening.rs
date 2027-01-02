//! Windows and screens in whole pixels, shared by whatever puts windows in their places.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Area {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Area {
        Area { x, y, w, h }
    }
    pub fn right(self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(self) -> i32 {
        self.y + self.h
    }
    pub fn holds(self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    pub fn overlaps(self, o: Area) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// The handle Windows has for it right now.
    pub id: isize,
    /// Names the device and where it is plugged in, and survives a restart.
    pub key: String,
    /// What it calls itself. May be empty.
    pub label: String,
    /// The part of it that is there for windows.
    pub room: Area,
    pub scale: f32,
    pub primary: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn neighbours_do_not_overlap() {
        let (a, b) = (Area::new(-100, 0, 100, 50), Area::new(0, 0, 100, 50));
        assert!(!a.overlaps(b) && a.overlaps(Area::new(-1, 0, 10, 10)));
        assert!(a.holds(-100, 0) && !a.holds(0, 0) && b.holds(0, 49));
    }
}
