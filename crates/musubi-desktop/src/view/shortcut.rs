//! Writing a shortcut instead of pressing it: a combination another app has taken, such as
//! a workspace switch, reaches that app before Musubi can record it.

use crate::i18n::msg;
use gpui::{
    AnyElement, ClickEvent, Context, IntoElement, Keystroke, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _, px,
};
use musubi_core::{Action, action::modifier};

use super::{MusubiWindow, chip};
use crate::keys;

/// The modifiers as their chips show them, by their bit in the stored mask.
const MODIFIERS: [(u8, &str); 4] = [
    (modifier::CONTROL, "⌃ Control"),
    (modifier::OPTION, "⌥ Option"),
    (modifier::SHIFT, "⇧ Shift"),
    (modifier::COMMAND, "⌘ Command"),
];

/// A shortcut being written: modifiers picked by chip, and the words typed.
#[derive(Clone, Debug, Default)]
pub(super) struct Composer {
    picked: u8,
    text: String,
}

impl Composer {
    fn typed(&self) -> keys::Typed {
        keys::parse(&self.text)
    }

    fn modifiers(&self) -> u8 {
        self.picked | self.typed().modifiers
    }

    fn action(&self) -> Option<Action> {
        self.typed().key.map(|usage| Action::Key {
            usage,
            modifiers: self.modifiers(),
        })
    }

    /// The last word, to offer the keys it may be starting.
    fn last_word(&self) -> &str {
        if self.text.ends_with([' ', '+']) {
            return "";
        }
        self.text.rsplit([' ', '+']).next().unwrap_or_default()
    }

    /// Puts `name` in place of the last word, ready for the next.
    fn complete(&mut self, name: &str) {
        let keep = self.text.len() - self.last_word().len();
        self.text.truncate(keep);
        self.text.push_str(name);
        self.text.push(' ');
    }

    /// A modifier chip turns its modifier off wherever it came from, and on as picked.
    fn flip(&mut self, bit: u8) {
        if self.typed().modifiers & bit == 0 {
            self.picked ^= bit;
            return;
        }
        self.picked &= !bit;
        self.text = self
            .text
            .split([' ', '+'])
            .filter(|word| keys::modifier(&word.to_lowercase()) != Some(bit))
            .collect::<Vec<_>>()
            .join(" ");
    }
}

impl MusubiWindow {
    pub(super) fn open_composer(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        self.recording = false;
        self.composer = Some(Composer::default());
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Takes a key for the composer while it is open; false when it is closed.
    pub(super) fn compose_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(composer) = self.composer.as_mut() else {
            return false;
        };
        match keystroke.key.as_str() {
            "escape" => self.composer = None,
            "enter" => {
                if let Some(action) = composer.action() {
                    self.composer = None;
                    self.assign(action, cx);
                    return true;
                }
            }
            "backspace" => {
                composer.text.pop();
            }
            _ => {
                let plain = !keystroke.modifiers.platform && !keystroke.modifiers.control;
                if let Some(typed) = keystroke.key_char.as_ref().filter(|_| plain) {
                    composer.text.push_str(typed);
                }
            }
        }
        cx.notify();
        true
    }

    pub(super) fn shortcut_composer(
        &self,
        composer: &Composer,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let l = self.lang;
        let modifiers = composer.modifiers();
        let action = composer.action();
        let word = composer.last_word().to_lowercase();
        let offers = if word.is_empty() || keys::modifier(&word).is_some() {
            Vec::new()
        } else {
            keys::starting_with(&word, 12)
        };
        let field = div()
            .px_3()
            .py(px(7.0))
            .rounded(px(p.radius_control))
            .border_1()
            .border_color(p.accent)
            .bg(p.control)
            .text_sm()
            .map(|field| {
                if composer.text.is_empty() {
                    field
                        .text_color(p.muted)
                        .child(l.t(msg::TYPE_THE_KEYS_LIKE_CTRL_ALT_F11))
                } else {
                    field.child(format!("{}▏", composer.text))
                }
            });
        let preview = div().text_sm().map(|preview| match action {
            Some(action) => preview.child(l.fill(msg::SHORTCUT_IS, &[&action.label()])),
            None => preview
                .text_color(p.muted)
                .child(l.t(msg::TYPE_OR_PICK_A_KEY_TO_01CC)),
        });
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(px(p.radius_card))
            .border_1()
            .border_color(p.border)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .children(MODIFIERS.map(|(bit, name)| {
                        chip(
                            p,
                            ("compose-modifier", usize::from(bit)),
                            name,
                            modifiers & bit != 0,
                        )
                        .on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| {
                                if let Some(composer) = this.composer.as_mut() {
                                    composer.flip(bit);
                                }
                                cx.notify();
                            },
                        ))
                    })),
            )
            .child(field)
            .when(!offers.is_empty(), |column| {
                column.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .children(
                            offers
                                .into_iter()
                                .enumerate()
                                .map(|(index, (name, usage))| {
                                    let shown = Action::Key {
                                        usage,
                                        modifiers: 0,
                                    }
                                    .label();
                                    chip(p, ("compose-key", index), shown, false).on_click(
                                        cx.listener(move |this, _: &ClickEvent, _, cx| {
                                            if let Some(composer) = this.composer.as_mut() {
                                                composer.complete(&name);
                                            }
                                            cx.notify();
                                        }),
                                    )
                                }),
                        ),
                )
            })
            .child(preview)
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(
                        chip(
                            p,
                            "compose-use",
                            l.t(msg::USE_THIS_SHORTCUT),
                            action.is_some(),
                        )
                        .when(action.is_none(), |chip| chip.opacity(0.5))
                        .on_click(cx.listener(
                            move |this, _: &ClickEvent, _, cx| {
                                if let Some(action) = action {
                                    this.composer = None;
                                    this.assign(action, cx);
                                }
                            },
                        )),
                    )
                    .child(chip(p, "compose-cancel", l.t(msg::CANCEL), false).on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.composer = None;
                            cx.notify();
                        }),
                    )),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_written_shortcut_becomes_its_action() {
        let composer = Composer {
            picked: 0,
            text: "ctrl alt f11".into(),
        };
        assert_eq!(
            composer.action(),
            Some(Action::Key {
                usage: 0x44,
                modifiers: 0b0101
            })
        );
    }

    #[test]
    fn a_picked_key_completes_the_last_word() {
        let mut composer = Composer {
            picked: 1,
            text: "alt f1".into(),
        };
        composer.complete("f11");
        assert_eq!(composer.text, "alt f11 ");
        assert_eq!(composer.modifiers(), 0b0101);
    }

    #[test]
    fn a_modifier_chip_removes_a_typed_modifier() {
        let mut composer = Composer {
            picked: 0,
            text: "ctrl alt f11".into(),
        };
        composer.flip(1);
        assert_eq!(composer.modifiers(), 0b0100);
        composer.flip(8);
        assert_eq!(composer.modifiers(), 0b1100);
    }
}
