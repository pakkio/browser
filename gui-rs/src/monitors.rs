//! Finds a second monitor so `Z` can show the file there while the browser stays on the first.

/// A monitor in physical desktop pixels: left, top, right, bottom.
pub type Area = [i32; 4];

/// The first monitor that does not contain `point`.
pub fn other_than(areas: &[Area], point: (i32, i32)) -> Option<Area> {
    if areas.len() < 2 {
        return None;
    }
    areas
        .iter()
        .copied()
        .find(|a| !(point.0 >= a[0] && point.0 < a[2] && point.1 >= a[1] && point.1 < a[3]))
}

#[cfg(windows)]
pub fn all() -> Vec<Area> {
    #[link(name = "user32")]
    extern "system" {
        fn EnumDisplayMonitors(
            hdc: isize,
            clip: *const Area,
            callback: unsafe extern "system" fn(isize, isize, *const Area, isize) -> i32,
            data: isize,
        ) -> i32;
    }

    unsafe extern "system" fn collect(_monitor: isize, _hdc: isize, rect: *const Area, data: isize) -> i32 {
        // SAFETY: `data` is the Vec passed below and `rect` is valid for the duration of the call
        unsafe { (*(data as *mut Vec<Area>)).push(*rect) };
        1
    }

    let mut areas: Vec<Area> = Vec::new();
    // SAFETY: the callback only runs during this call, while `areas` is alive
    unsafe { EnumDisplayMonitors(0, std::ptr::null(), collect, &mut areas as *mut _ as isize) };
    areas
}

#[cfg(not(windows))]
pub fn all() -> Vec<Area> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::other_than;

    #[test]
    fn picks_the_monitor_the_window_is_not_on() {
        let a = [0, 0, 1920, 1080];
        let b = [-1280, 0, 0, 720];
        assert_eq!(other_than(&[a, b], (100, 100)), Some(b));
        assert_eq!(other_than(&[a, b], (-100, 100)), Some(a));
        assert_eq!(other_than(&[a], (100, 100)), None);
    }
}
