//! delu: the window's size in device pixels and its density. Plain Rust with no Android in it,
//! so its tests run on the development machine.

/// The one holder of the window's size. [`WindowSize::set`] is the only way to change it and says
/// whether it did: a size cannot be stored without the app being told. Both a new surface and a
/// resize of the one there is go through it, so a window that turned while the app was away is
/// laid out at its new size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WindowSize {
    width: i32,
    height: i32,
    scale_factor: f32,
}

impl WindowSize {
    /// The size of a window asked for in logical pixels, before the system has given a surface.
    pub(crate) fn from_logical(width: f32, height: f32, scale_factor: f32) -> Self {
        // Rounded: the logical size of a surface gives back its pixels.
        Self {
            width: (width * scale_factor).round() as i32,
            height: (height * scale_factor).round() as i32,
            scale_factor,
        }
    }

    /// Takes the size the system now reports; `true` when it differs from the one held.
    #[must_use]
    pub(crate) fn set(&mut self, width: i32, height: i32, scale_factor: f32) -> bool {
        let new = Self {
            width,
            height,
            scale_factor,
        };
        std::mem::replace(self, new) != new
    }

    /// Width and height in device pixels.
    pub(crate) fn device(self) -> (i32, i32) {
        (self.width, self.height)
    }

    /// Width and height in logical pixels.
    pub(crate) fn logical(self) -> (f32, f32) {
        (
            self.width as f32 / self.scale_factor,
            self.height as f32 / self.scale_factor,
        )
    }

    pub(crate) fn scale_factor(self) -> f32 {
        self.scale_factor
    }
}

#[cfg(test)]
mod tests {
    use super::WindowSize;

    #[test]
    fn a_turn_is_reported_once() {
        let mut size = WindowSize::from_logical(914.2857, 411.42856, 2.625);
        assert_eq!(size.device(), (2400, 1080));
        assert!(size.set(1080, 2400, 2.625));
        assert!(!size.set(1080, 2400, 2.625));
        assert_eq!(size.device(), (1080, 2400));
    }

    #[test]
    fn a_density_change_alone_is_reported() {
        let mut size = WindowSize::from_logical(411.42856, 914.2857, 2.625);
        assert!(size.set(1080, 2400, 3.0));
        assert_eq!(size.logical(), (360., 800.));
        assert_eq!(size.scale_factor(), 3.0);
    }

    #[test]
    fn the_logical_size_of_a_surface_gives_back_its_pixels() {
        for scale in [1.5, 2.0, 2.625, 2.75, 3.0, 3.5] {
            for pixels in 1..=4096 {
                let logical = pixels as f32 / scale;
                let size = WindowSize::from_logical(logical, logical, scale);
                assert_eq!(size.device(), (pixels, pixels), "at {scale}");
            }
        }
    }
}
