#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Macos,
    WindowsOrLinux,
}

impl Platform {
    #[must_use]
    pub fn current() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self::Macos
        }
        #[cfg(not(target_os = "macos"))]
        {
            Self::WindowsOrLinux
        }
    }

    #[must_use]
    pub fn is_mac(self) -> bool {
        self == Self::Macos
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers(u8);

impl Modifiers {
    pub const CONTROL: Self = Self(1 << 0);
    pub const ALT: Self = Self(1 << 1);
    pub const SHIFT: Self = Self(1 << 2);
    pub const COMMAND: Self = Self(1 << 3);

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[must_use]
    pub fn secondary(platform: Platform) -> Self {
        if platform.is_mac() {
            Self::COMMAND
        } else {
            Self::CONTROL
        }
    }

    #[must_use]
    pub fn secondary_shift(platform: Platform) -> Self {
        Self::secondary(platform).union(Self::SHIFT)
    }

    #[must_use]
    pub fn label(self, platform: Platform) -> String {
        let flags = [
            (Self::CONTROL, "⌃", "Ctrl"),
            (Self::ALT, "⌥", "Alt"),
            (Self::COMMAND, "⌘", "Cmd"),
            (Self::SHIFT, "⇧", "Shift"),
        ];
        let parts: Vec<&str> = flags
            .iter()
            .filter(|(flag, _, _)| self.contains(*flag))
            .map(|(_, mac, pc)| if platform.is_mac() { *mac } else { *pc })
            .collect();
        if platform.is_mac() {
            parts.concat()
        } else {
            parts.join("+")
        }
    }
}

#[derive(Clone, Copy, Debug, Ord, PartialOrd, PartialEq, Eq)]
pub enum Action {
    Back,
    Forward,
    CommandPalette,
    ToggleLeftPanel,
    ToggleRightPanel,
    Save,
    Find,
    Refresh,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyBinding {
    pub action: Action,
    pub key: &'static str,
    pub modifiers: Modifiers,
}

impl KeyBinding {
    #[must_use]
    pub fn label(self, platform: Platform) -> String {
        let mods = self.modifiers.label(platform);
        let key = display_key(self.key);
        if mods.is_empty() {
            key
        } else if platform.is_mac() {
            format!("{mods}{key}")
        } else {
            format!("{mods}+{key}")
        }
    }
}

pub const LEFT_BRACKET: &str = "[";
pub const RIGHT_BRACKET: &str = "]";
pub const LEFT_ARROW: &str = "left";
pub const RIGHT_ARROW: &str = "right";

fn display_key(key: &str) -> String {
    if key.chars().count() == 1 {
        key.to_uppercase()
    } else {
        key.to_owned()
    }
}

#[must_use]
pub fn back_binding(platform: Platform) -> KeyBinding {
    if platform.is_mac() {
        KeyBinding {
            action: Action::Back,
            key: LEFT_BRACKET,
            modifiers: Modifiers::secondary(platform),
        }
    } else {
        KeyBinding {
            action: Action::Back,
            key: LEFT_ARROW,
            modifiers: Modifiers::ALT,
        }
    }
}

#[must_use]
pub fn forward_binding(platform: Platform) -> KeyBinding {
    if platform.is_mac() {
        KeyBinding {
            action: Action::Forward,
            key: RIGHT_BRACKET,
            modifiers: Modifiers::secondary(platform),
        }
    } else {
        KeyBinding {
            action: Action::Forward,
            key: RIGHT_ARROW,
            modifiers: Modifiers::ALT,
        }
    }
}

#[must_use]
pub fn secondary_bindings(platform: Platform) -> [KeyBinding; 6] {
    [
        KeyBinding {
            action: Action::CommandPalette,
            key: "k",
            modifiers: Modifiers::secondary(platform),
        },
        KeyBinding {
            action: Action::ToggleLeftPanel,
            key: "b",
            modifiers: Modifiers::secondary(platform),
        },
        KeyBinding {
            action: Action::ToggleRightPanel,
            key: "b",
            modifiers: Modifiers::secondary_shift(platform),
        },
        KeyBinding {
            action: Action::Save,
            key: "s",
            modifiers: Modifiers::secondary(platform),
        },
        KeyBinding {
            action: Action::Find,
            key: "f",
            modifiers: Modifiers::secondary(platform),
        },
        KeyBinding {
            action: Action::Refresh,
            key: "r",
            modifiers: Modifiers::secondary(platform),
        },
    ]
}

#[must_use]
pub fn bindings(platform: Platform) -> Vec<KeyBinding> {
    let secondary = secondary_bindings(platform);
    vec![
        back_binding(platform),
        forward_binding(platform),
        secondary[0],
        secondary[1],
        secondary[2],
        secondary[3],
        secondary[4],
        secondary[5],
    ]
}

#[cfg(test)]
mod tests {
    use super::{Action, KeyBinding, Modifiers, Platform, back_binding, bindings, forward_binding};

    #[test]
    fn macos_back_and_forward_use_secondary_command_with_brackets() {
        assert_eq!(
            back_binding(Platform::Macos),
            KeyBinding {
                action: Action::Back,
                key: "[",
                modifiers: Modifiers::COMMAND
            }
        );
        assert_eq!(
            forward_binding(Platform::Macos),
            KeyBinding {
                action: Action::Forward,
                key: "]",
                modifiers: Modifiers::COMMAND
            }
        );
        assert_eq!(back_binding(Platform::Macos).label(Platform::Macos), "⌘[");
        assert_eq!(
            forward_binding(Platform::Macos).label(Platform::Macos),
            "⌘]"
        );
    }

    #[test]
    fn windows_linux_back_and_forward_use_alt_arrows() {
        assert_eq!(
            back_binding(Platform::WindowsOrLinux),
            KeyBinding {
                action: Action::Back,
                key: "left",
                modifiers: Modifiers::ALT
            }
        );
        assert_eq!(
            forward_binding(Platform::WindowsOrLinux),
            KeyBinding {
                action: Action::Forward,
                key: "right",
                modifiers: Modifiers::ALT
            }
        );
        assert_eq!(
            back_binding(Platform::WindowsOrLinux).label(Platform::WindowsOrLinux),
            "Alt+left"
        );
        assert_eq!(
            forward_binding(Platform::WindowsOrLinux).label(Platform::WindowsOrLinux),
            "Alt+right"
        );
    }

    #[test]
    fn secondary_is_command_on_mac_and_control_elsewhere() {
        assert_eq!(Modifiers::secondary(Platform::Macos), Modifiers::COMMAND);
        assert_eq!(
            Modifiers::secondary(Platform::WindowsOrLinux),
            Modifiers::CONTROL
        );
        assert_eq!(
            Modifiers::secondary_shift(Platform::WindowsOrLinux),
            Modifiers::CONTROL.union(Modifiers::SHIFT)
        );
    }

    #[test]
    fn secondary_shortcuts_share_one_key_set_across_platforms() {
        let secondary_keys = |platform| {
            bindings(platform)
                .into_iter()
                .filter(|b| {
                    !b.modifiers.contains(Modifiers::ALT)
                        && !matches!(b.action, Action::Back | Action::Forward)
                })
                .map(|b| (b.action, b.key))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            secondary_keys(Platform::Macos),
            secondary_keys(Platform::WindowsOrLinux)
        );

        let labels: Vec<_> = bindings(Platform::Macos)
            .iter()
            .map(|b| b.label(Platform::Macos))
            .collect();
        assert_eq!(labels, ["⌘[", "⌘]", "⌘K", "⌘B", "⌘⇧B", "⌘S", "⌘F", "⌘R"]);
        let labels: Vec<_> = bindings(Platform::WindowsOrLinux)
            .iter()
            .map(|b| b.label(Platform::WindowsOrLinux))
            .collect();
        assert_eq!(
            labels,
            [
                "Alt+left",
                "Alt+right",
                "Ctrl+K",
                "Ctrl+B",
                "Ctrl+Shift+B",
                "Ctrl+S",
                "Ctrl+F",
                "Ctrl+R"
            ]
        );
    }

    #[test]
    fn every_action_is_bound_exactly_once() {
        for platform in [Platform::Macos, Platform::WindowsOrLinux] {
            let actions: std::collections::BTreeSet<_> =
                bindings(platform).iter().map(|b| b.action).collect();
            assert_eq!(actions.len(), bindings(platform).len(), "{platform:?}");
        }
    }
}
