//! A plugin's settings page, as data: the numbers it asks for, each with
//! its range, steps, unit and a note. The viewer draws it as a dialog, and
//! `theia-cli` takes each setting as a flag, so both ask for the same
//! things. Only whole numbers so far; choices or text come when a plugin
//! needs them.

use std::collections::BTreeMap;

/// The value of each setting, by key.
pub type Values = BTreeMap<String, i64>;

/// One number a plugin asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    /// Its name in plugins.toml, and its flag with `--` before it and `-`
    /// for `_`: `sdr_white` is `--sdr-white`.
    pub key: String,
    pub label: String,
    pub default: i64,
    pub min: i64,
    pub max: i64,
    /// What ← and → add, and with Shift.
    pub step: i64,
    pub big_step: i64,
    /// Such as "nits"; empty for none.
    pub unit: String,
    /// A line under it saying what it does.
    pub note: Option<String>,
    /// A slider that spreads its range out evenly in ratios, for ranges
    /// such as 100 to 10,000.
    pub logarithmic: bool,
}

impl Setting {
    /// A setting stepped by 1, and by 10 with Shift.
    pub fn new(key: &str, label: &str, default: i64, min: i64, max: i64) -> Self {
        debug_assert!(
            min <= default && default <= max,
            "{key}'s default is outside its range"
        );
        Self {
            key: key.to_owned(),
            label: label.to_owned(),
            default,
            min,
            max,
            step: 1,
            big_step: 10,
            unit: String::new(),
            note: None,
            logarithmic: false,
        }
    }

    pub fn unit(mut self, unit: &str) -> Self {
        unit.clone_into(&mut self.unit);
        self
    }

    pub fn note(mut self, note: &str) -> Self {
        self.note = Some(note.to_owned());
        self
    }

    pub fn steps(mut self, step: i64, big_step: i64) -> Self {
        self.step = step;
        self.big_step = big_step;
        self
    }

    pub fn logarithmic(mut self) -> Self {
        self.logarithmic = true;
        self
    }

    /// Its flag, as `--sdr-white`.
    pub fn flag(&self) -> String {
        format!("--{}", self.key.replace('_', "-"))
    }

    pub fn clamp(&self, value: i64) -> i64 {
        value.clamp(self.min, self.max)
    }

    /// `value` with its unit, as "203 nits".
    pub fn with_unit(&self, value: i64) -> String {
        match self.unit.as_str() {
            "" => value.to_string(),
            "%" | "×" => format!("{value}{}", self.unit),
            unit => format!("{value} {unit}"),
        }
    }

    /// Where `value` sits on a slider, from 0 to 1.
    pub fn position(&self, value: i64) -> f64 {
        let (min, max, value) = (self.min as f64, self.max as f64, self.clamp(value) as f64);
        if max <= min {
            0.0
        } else if self.logarithmic && min > 0.0 {
            (value / min).ln() / (max / min).ln()
        } else {
            (value - min) / (max - min)
        }
    }

    /// The value at `position` on a slider, from 0 to 1, on a whole step.
    pub fn at_position(&self, position: f64) -> i64 {
        let (min, max) = (self.min as f64, self.max as f64);
        let position = position.clamp(0.0, 1.0);
        let value = if self.logarithmic && min > 0.0 {
            min * (max / min).powf(position)
        } else {
            min + position * (max - min)
        };
        let step = self.step.max(1) as f64;
        self.clamp(((value / step).round() * step) as i64)
    }
}

/// The settings a plugin asks for, in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub settings: Vec<Setting>,
}

impl Page {
    pub fn new(settings: Vec<Setting>) -> Self {
        Self { settings }
    }

    pub fn setting(&self, key: &str) -> Option<&Setting> {
        self.settings.iter().find(|setting| setting.key == key)
    }

    pub fn defaults(&self) -> Values {
        self.settings
            .iter()
            .map(|setting| (setting.key.clone(), setting.default))
            .collect()
    }

    /// Each setting at `saved`'s value, kept in its range, or at its
    /// default when there is none.
    pub fn start(&self, saved: impl Fn(&str) -> Option<i64>) -> Values {
        self.settings
            .iter()
            .map(|setting| {
                let value =
                    saved(&setting.key).map_or(setting.default, |value| setting.clamp(value));
                (setting.key.clone(), value)
            })
            .collect()
    }

    /// `values` as flags, in the page's order: `--sdr-white 203 …`.
    pub fn flags(&self, values: &Values) -> Vec<String> {
        self.settings
            .iter()
            .flat_map(|setting| {
                let value = values.get(&setting.key).copied().unwrap_or(setting.default);
                [setting.flag(), value.to_string()]
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peak_cap() -> Setting {
        Setting::new("peak_cap", "Peak cap", 800, 100, 10_000)
            .unit("nits")
            .steps(10, 100)
            .logarithmic()
    }

    #[test]
    fn a_key_is_its_flag() {
        assert_eq!(peak_cap().flag(), "--peak-cap");
        assert_eq!(peak_cap().with_unit(800), "800 nits");
        assert_eq!(
            Setting::new("scale", "Scale", 2, 1, 4)
                .unit("×")
                .with_unit(2),
            "2×"
        );
    }

    #[test]
    fn a_logarithmic_slider_puts_800_near_the_middle() {
        let setting = peak_cap();
        assert!((setting.position(800) - 0.4515).abs() < 0.001);
        assert_eq!(setting.at_position(0.5), 1000);
        assert_eq!(setting.at_position(setting.position(800)), 800);
        assert_eq!(setting.at_position(1.5), 10_000);
        let quality = Setting::new("quality", "JPEG quality", 95, 1, 100);
        assert_eq!(quality.at_position(quality.position(95)), 95);
    }

    #[test]
    fn the_page_starts_from_saved_values_within_range() {
        let page = Page::new(vec![
            Setting::new("sdr_white", "SDR white", 203, 80, 1000),
            peak_cap(),
        ]);
        let values = page.start(|key| (key == "peak_cap").then_some(50_000));
        assert_eq!(values["sdr_white"], 203);
        assert_eq!(values["peak_cap"], 10_000);
        assert_eq!(
            page.flags(&values),
            ["--sdr-white", "203", "--peak-cap", "10000"]
        );
    }
}
