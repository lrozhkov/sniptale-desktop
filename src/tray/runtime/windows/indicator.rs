//! Keep the shell icon alive while the tray loop advances an Iris transition.

use std::{
    io,
    time::{Duration, Instant},
};

use crate::tray::icon::{
    motion::{Frame, Motion, timed_tooltip},
    pixels::Sheet,
    state::TrayIconVariant,
    windows::{
        WindowsTrayIcon, WindowsTrayIconImage, load_resource_icon, tray_animation_enabled,
        tray_icon_size,
    },
};

#[derive(Debug)]
pub(super) struct Indicator {
    start: Instant,
    motion: Motion,
    active: TrayIconVariant,
    session: u64,
    caption: String,
    target: TrayIconVariant,
    seconds: Option<u64>,
    pub(super) tooltip: String,
    size: usize,
    check_size_at: Duration,
    sheet: Option<Sheet>,
    displayed: Option<Frame>,
}

impl Indicator {
    pub(super) fn new() -> Self {
        Self {
            start: Instant::now(),
            motion: Motion::default(),
            active: TrayIconVariant::Normal,
            session: 0,
            caption: String::new(),
            target: TrayIconVariant::Normal,
            seconds: None,
            tooltip: String::new(),
            size: 0,
            check_size_at: Duration::ZERO,
            sheet: None,
            displayed: None,
        }
    }

    pub(super) fn target(&mut self, variant: TrayIconVariant, caption: &str) -> &str {
        self.target = variant;
        caption.clone_into(&mut self.caption);
        // A menu update or an Explorer restart can precede the next animation tick.
        self.seconds = match variant {
            TrayIconVariant::Normal => None,
            _ => Some(self.seconds.unwrap_or(0)),
        };
        self.tooltip = timed_tooltip(&self.caption, self.seconds);
        &self.tooltip
    }

    pub(super) fn refresh(&mut self, icon: &mut WindowsTrayIcon, seconds: u64, session: u64) {
        let now = self.start.elapsed();
        if self.active != self.target || self.session != session {
            let from = if self.session == session || self.target == TrayIconVariant::Normal {
                self.active
            } else {
                TrayIconVariant::Normal
            };
            if from != self.target {
                self.motion
                    .change(from, self.target, now, tray_animation_enabled());
            }
            self.session = session;
            self.active = self.target;
        }
        let visible = (self.active != TrayIconVariant::Normal).then_some(seconds);
        let tip_changed = self.tooltip.is_empty() || self.seconds != visible;
        if tip_changed {
            self.seconds = visible;
            self.tooltip = timed_tooltip(&self.caption, self.seconds);
        }

        if now >= self.check_size_at {
            self.check_size_at = now + Duration::from_secs(1);
            let size = tray_icon_size();
            if size != self.size {
                self.sheet = Sheet::load(size);
                self.size = size;
                self.displayed = None;
            }
        }
        let frame = self.motion.sample(now, self.active, seconds);
        if self.displayed != Some(frame) {
            self.install(icon, frame);
        } else if tip_changed {
            let _ = icon.update_tooltip(&self.tooltip);
        }
    }

    fn install(&mut self, icon: &mut WindowsTrayIcon, frame: Frame) {
        let installed = self
            .sheet
            .as_ref()
            .and_then(|sheet| WindowsTrayIconImage::from_frame(sheet, frame))
            .is_some_and(|image| icon.update_icon(image, &self.tooltip).is_ok());
        if installed || self.install_static(icon).is_ok() {
            self.displayed = Some(frame);
        }
    }

    fn install_static(&self, icon: &mut WindowsTrayIcon) -> io::Result<()> {
        icon.update_icon(load_resource_icon(self.active)?, &self.tooltip)
    }
}

#[cfg(test)]
mod tests {
    use super::{Indicator, TrayIconVariant::*};

    #[test]
    fn caption_is_ready_before_the_next_tick_or_taskbar_restart() {
        let mut indicator = Indicator::new();
        assert_eq!(indicator.target(Normal, "Ready"), "Ready");
        assert_eq!(indicator.target(Recording, "Live"), "Live · 0:00:00");
        indicator.seconds = Some(83);
        assert_eq!(indicator.target(Paused, "Paused"), "Paused · 0:01:23");
        assert_eq!(indicator.target(Paused, "Пауза"), "Пауза · 0:01:23");
        assert_eq!(indicator.target(Normal, "Repair"), "Repair");
        assert_eq!(indicator.target(Recording, "Live"), "Live · 0:00:00");
    }
}
