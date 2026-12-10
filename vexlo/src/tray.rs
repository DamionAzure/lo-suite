//! A system tray (notification area / menu bar) icon with a menu, for apps that live in the background.
//!
//! * Linux: the StatusNotifierItem protocol over D-Bus (what KDE, and GNOME with the AppIndicator extension, show),
//!   in pure Rust through `ksni`: no GTK needed.
//! * Windows and macOS: the `tray-icon` crate. It must be created on the thread that runs the window loop, which is
//!   where the shell creates it.
//! * Without the `tray` cargo feature, or where there is no tray, `start` returns an error and the app carries on
//!   without one (an app should always keep another way to quit).
//!
//! The menu is a list of `(id, label)`; choosing one makes `poll` return its id.
use crate::app::TraySpec;
use std::sync::mpsc::{Receiver, channel};

pub struct Tray {
    rx: Receiver<u32>,
    _keep: Box<dyn std::any::Any>,
}

impl Tray {
    /// Menu items chosen since the last call.
    pub fn poll(&mut self) -> Vec<u32> {
        let mut out: Vec<u32> = self.rx.try_iter().collect();
        out.extend(imp::extra_events());
        out
    }
}

/// Show the icon. `Err` says why not (no tray on this desktop, feature off, ...).
pub fn start(spec: &TraySpec) -> Result<Tray, String> {
    let (tx, rx) = channel();
    let keep = imp::start(spec, tx)?;
    Ok(Tray { rx, _keep: keep })
}

/// 0xAARRGGBB bytes, network order, as the StatusNotifierItem protocol wants them, from straight RGBA.
pub fn argb_from_rgba(rgba: &[u8]) -> Vec<u8> {
    rgba.chunks_exact(4).flat_map(|p| [p[3], p[0], p[1], p[2]]).collect()
}

/// A plain round icon (so an app need not draw one): a filled circle with a lighter ring, `size` pixels square.
pub fn dot_icon(size: u32, rgb: [u8; 3]) -> Vec<u8> {
    let c = (size as f32 - 1.0) / 2.0;
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt() / (size as f32 / 2.0);
            let (a, k) = if d > 1.0 { (0u8, 1.0) } else if d > 0.82 { (255, 1.35) } else { (255, 1.0) };
            let f = |v: u8| ((v as f32 * k).min(255.0)) as u8;
            out.extend_from_slice(&[f(rgb[0]), f(rgb[1]), f(rgb[2]), a]);
        }
    }
    out
}

#[cfg(all(feature = "tray", target_os = "linux"))]
mod imp {
    use super::*;
    use ksni::{MenuItem, blocking::TrayMethods, menu::StandardItem};

    struct T {
        spec: TraySpec,
        tx: std::sync::mpsc::Sender<u32>,
    }

    impl ksni::Tray for T {
        fn id(&self) -> String {
            "vexlo-companion".into()
        }
        fn title(&self) -> String {
            self.spec.tooltip.clone()
        }
        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            match &self.spec.icon {
                Some((rgba, w, h)) => vec![ksni::Icon { width: *w as i32, height: *h as i32, data: argb_from_rgba(rgba) }],
                None => vec![],
            }
        }
        fn menu(&self) -> Vec<MenuItem<Self>> {
            self.spec
                .items
                .iter()
                .map(|(id, label)| {
                    let id = *id;
                    StandardItem { label: label.clone(), activate: Box::new(move |t: &mut T| drop(t.tx.send(id))), ..Default::default() }.into()
                })
                .collect()
        }
    }

    pub fn start(spec: &TraySpec, tx: std::sync::mpsc::Sender<u32>) -> Result<Box<dyn std::any::Any>, String> {
        let handle = T { spec: spec.clone(), tx }.spawn().map_err(|e| format!("no system tray here: {e}"))?;
        Ok(Box::new(handle))
    }

    pub fn extra_events() -> Vec<u32> {
        vec![]
    }
}

#[cfg(all(feature = "tray", any(windows, target_os = "macos")))]
mod imp {
    use super::*;
    use tray_icon::{
        Icon, TrayIconBuilder,
        menu::{Menu, MenuEvent, MenuItem},
    };

    pub fn start(spec: &TraySpec, _tx: std::sync::mpsc::Sender<u32>) -> Result<Box<dyn std::any::Any>, String> {
        let menu = Menu::new();
        for (id, label) in &spec.items {
            menu.append(&MenuItem::with_id(id.to_string(), label, true, None)).map_err(|e| e.to_string())?;
        }
        let mut b = TrayIconBuilder::new().with_menu(Box::new(menu)).with_tooltip(&spec.tooltip);
        if let Some((rgba, w, h)) = &spec.icon {
            if let Ok(icon) = Icon::from_rgba(rgba.clone(), *w, *h) {
                b = b.with_icon(icon);
            }
        }
        Ok(Box::new(b.build().map_err(|e| e.to_string())?))
    }

    /// The menu events come on the crate's own channel rather than ours.
    pub fn extra_events() -> Vec<u32> {
        MenuEvent::receiver().try_iter().filter_map(|e| e.id.0.parse().ok()).collect()
    }
}

#[cfg(not(all(feature = "tray", any(target_os = "linux", windows, target_os = "macos"))))]
mod imp {
    use super::*;

    pub fn start(_spec: &TraySpec, _tx: std::sync::mpsc::Sender<u32>) -> Result<Box<dyn std::any::Any>, String> {
        Err("this build has no tray support (build with the `tray` feature)".into())
    }

    pub fn extra_events() -> Vec<u32> {
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_reordered_for_the_status_notifier_protocol() {
        assert_eq!(argb_from_rgba(&[1, 2, 3, 4, 10, 20, 30, 40]), vec![4, 1, 2, 3, 40, 10, 20, 30]);
    }

    #[test]
    fn the_default_icon_is_a_round_dot_with_clear_corners() {
        let icon = dot_icon(32, [200, 120, 90]);
        assert_eq!(icon.len(), 32 * 32 * 4);
        assert_eq!(icon[3], 0, "corner is see-through");
        let mid = (16 * 32 + 16) * 4;
        assert_eq!(&icon[mid..mid + 4], &[200, 120, 90, 255]);
    }

    #[test]
    fn menu_choices_come_back_through_the_channel_that_the_platform_code_uses() {
        // the channel half of Tray, with no real tray behind it
        let (tx, rx) = channel();
        let mut t = Tray { rx, _keep: Box::new(()) };
        tx.send(3).unwrap();
        tx.send(7).unwrap();
        assert_eq!(t.poll(), vec![3, 7]);
        assert!(t.poll().is_empty());
    }

    #[cfg(not(feature = "tray"))]
    #[test]
    fn without_the_feature_it_says_so_instead_of_failing() {
        let spec = TraySpec { tooltip: "x".into(), icon: None, items: vec![(1, "a".into())] };
        assert!(start(&spec).is_err());
    }
}
