//! One shortcut: parsed from GTK accelerator syntax or the form people write, compared, and shown
//! in both.

#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each modifier is an independent flag, as in GTK accelerator syntax"
)]
pub struct Accel {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub other_modifier: bool,
    pub key: String,
}

impl Accel {
    /// Reads `Ctrl+Shift+M`, as [`Self::label`] writes it, or GTK's `<Control><Shift>m`, as the
    /// shortcuts file keeps it.
    pub fn parse(text: &str) -> Result<Self, String> {
        let invalid =
            || format!("‘{text}’ is not a valid shortcut. Write it like F8 or Ctrl+Shift+F8.");
        let mut accel = Self {
            shift: false,
            control: false,
            alt: false,
            other_modifier: false,
            key: String::new(),
        };
        let mut rest = text.trim();
        if rest.starts_with('<') {
            while let Some(inner) = rest.strip_prefix('<') {
                let (name, after) = inner.split_once('>').ok_or_else(invalid)?;
                accel.add_modifier(name).ok_or_else(invalid)?;
                rest = after;
            }
        } else {
            while let Some((name, after)) = rest.split_once('+') {
                accel.add_modifier(name.trim()).ok_or_else(invalid)?;
                rest = after.trim_start();
            }
        }
        accel.key = canonical_key(rest).ok_or_else(invalid)?;
        Ok(accel)
    }

    fn add_modifier(&mut self, name: &str) -> Option<()> {
        match name.to_ascii_lowercase().as_str() {
            "shift" => self.shift = true,
            "control" | "ctrl" | "ctl" | "primary" => self.control = true,
            "alt" | "mod1" => self.alt = true,
            "super" | "hyper" | "meta" | "release" => self.other_modifier = true,
            _ => return None,
        }
        Some(())
    }

    pub fn function_key(&self) -> Option<u8> {
        let digits = self.key.strip_prefix('F')?;
        if digits.starts_with('0') {
            return None;
        }
        digits.parse::<u8>().ok().filter(|n| (1..=35).contains(n))
    }

    pub fn to_gtk(&self) -> String {
        let mut out = String::new();
        for (on, name) in [
            (self.shift, "<Shift>"),
            (self.control, "<Control>"),
            (self.alt, "<Alt>"),
        ] {
            if on {
                out.push_str(name);
            }
        }
        out.push_str(&self.key);
        out
    }

    pub fn label(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (on, name) in [
            (self.control, "Ctrl"),
            (self.shift, "Shift"),
            (self.alt, "Alt"),
        ] {
            if on {
                parts.push(name.to_owned());
            }
        }
        parts.push(match self.key.as_str() {
            "Return" => "Enter".to_owned(),
            "question" => "?".to_owned(),
            "Escape" => "Esc".to_owned(),
            key if key.chars().count() == 1 => key.to_ascii_uppercase(),
            key => key.to_owned(),
        });
        parts.join("+")
    }

    pub(super) fn same_combination(&self, other: &Self) -> bool {
        self.shift == other.shift
            && self.control == other.control
            && self.alt == other.alt
            && self.other_modifier == other.other_modifier
            && self.key.eq_ignore_ascii_case(&other.key)
    }
}

/// GTK's name for `key`, from that name or from the one [`Accel::label`] shows.
fn canonical_key(key: &str) -> Option<String> {
    match key.to_ascii_lowercase().as_str() {
        "?" => return Some("question".to_owned()),
        "enter" => return Some("Return".to_owned()),
        "esc" => return Some("Escape".to_owned()),
        _ => {}
    }
    if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    if key.len() == 1 {
        return Some(key.to_ascii_lowercase());
    }
    Some(match key.strip_prefix(['f', 'F']) {
        Some(digits) if digits.chars().all(|c| c.is_ascii_digit()) => format!("F{digits}"),
        _ => key.to_owned(),
    })
}
