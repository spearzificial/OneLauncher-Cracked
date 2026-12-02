use freya::prelude::*;
use freya::query::MutationStateData;

use crate::components::{Button, Icon, IconType, OverlayPopup, TextInput};
use crate::hooks::{AddElyByAccountKeys, ely_by_wants_code, use_add_ely_by_account};
use crate::i18n::t;
use crate::theme::{colors, rounded, text_size};
use crate::ui::border_all_color;

/// Signs in to an Ely.by account with its login and password. Accounts with
/// two-factor auth get a code field once Ely.by asks for it.
#[derive(PartialEq)]
pub struct ElyByLoginDialog {
    /// Filled in when signing an expired account back in
    pub login: Option<String>,
    pub on_close: EventHandler<()>,
}

impl Component for ElyByLoginDialog {
    fn render(&self) -> impl IntoElement {
        let add = use_add_ely_by_account();
        let prefill = self.login.clone().unwrap_or_default();
        let login = use_state(move || prefill);
        let password = use_state(String::new);
        let code = use_state(String::new);
        let mut wants_code = use_state(|| false);
        let mut submitted = use_state(|| false);
        let on_close = self.on_close.clone();

        let (pending, error) = match &*add.read().state() {
            MutationStateData::Loading { .. } => (true, None),
            MutationStateData::Settled { res: Err(err), .. } => (false, Some(err.to_string())),
            _ => (false, None),
        };

        use_side_effect({
            let on_close = on_close.clone();
            move || {
                if !*submitted.read() {
                    return;
                }
                match &*add.read().state() {
                    MutationStateData::Settled { res: Ok(_), .. } => {
                        submitted.set(false);
                        on_close.call(());
                    }
                    MutationStateData::Settled { res: Err(err), .. } => {
                        submitted.set(false);
                        if ely_by_wants_code(err) {
                            wants_code.set(true);
                        }
                    }
                    _ => {}
                }
            }
        });

        let show_code = *wants_code.read();
        let submit = EventHandler::new(move |()| {
            let login_value = login.peek().trim().to_string();
            let password_value = password.peek().clone();
            if login_value.is_empty() || password_value.is_empty() || *submitted.peek() {
                return;
            }
            let totp = show_code
                .then(|| code.peek().trim().to_string())
                .filter(|c| !c.is_empty());
            submitted.set(true);
            add.mutate(AddElyByAccountKeys {
                login: login_value,
                password: password_value,
                totp,
            });
        });

        // The two-factor prompt is guidance, not a failure, once its field is up
        let error = error.filter(|_| !(show_code && code.read().trim().is_empty()));

        OverlayPopup::new()
            .on_close({
                let on_close = on_close.clone();
                move |()| on_close.call(())
            })
            .child(
                rect()
                    .width(Size::window_percent(100.))
                    .height(Size::window_percent(100.))
                    .center()
                    .child(
                        rect()
                            .vertical()
                            .width(Size::px(380.))
                            .max_width(Size::window_percent(90.))
                            .spacing(16.)
                            .padding(Gaps::new_all(20.))
                            .corner_radius(rounded(16.))
                            .background(colors::page_elevated())
                            .border(border_all_color(1., colors::component_border()))
                            .child(
                                rect()
                                    .vertical()
                                    .width(Size::fill())
                                    .spacing(4.)
                                    .child(
                                        label()
                                            .text(t("oneclient.components.ely_by_login.title"))
                                            .font_size(text_size(18.))
                                            .font_weight(FontWeight::SEMI_BOLD)
                                            .color(colors::fg_primary()),
                                    )
                                    .child(
                                        label()
                                            .text(t("oneclient.components.ely_by_login.subtitle"))
                                            .font_size(text_size(12.))
                                            .color(colors::fg_secondary()),
                                    ),
                            )
                            .child(field(
                                t("oneclient.components.ely_by_login.login"),
                                TextInput::new(login)
                                    .auto_focus(true)
                                    .placeholder(t("oneclient.components.ely_by_login.login_placeholder"))
                                    .width(Size::fill())
                                    .on_submit({
                                        let submit = submit.clone();
                                        move |_| submit.call(())
                                    }),
                            ))
                            .child(field(
                                t("oneclient.components.ely_by_login.password"),
                                TextInput::new(password)
                                    .mode(InputMode::new_password())
                                    .width(Size::fill())
                                    .on_submit({
                                        let submit = submit.clone();
                                        move |_| submit.call(())
                                    }),
                            ))
                            .maybe_child(show_code.then(|| {
                                let submit = submit.clone();
                                field(
                                    t("oneclient.components.ely_by_login.code"),
                                    TextInput::new(code)
                                        .auto_focus(true)
                                        .placeholder("123456")
                                        .width(Size::fill())
                                        .on_submit(move |_| submit.call(())),
                                )
                            }))
                            .maybe_child(show_code.then(|| {
                                message(
                                    IconType::Key01,
                                    t("oneclient.components.ely_by_login.code_hint").to_string(),
                                    colors::fg_secondary(),
                                )
                            }))
                            .maybe_child(error.map(|text| {
                                message(IconType::AlertTriangle, text, colors::danger())
                            }))
                            .child(
                                rect()
                                    .horizontal()
                                    .width(Size::fill())
                                    .main_align(Alignment::End)
                                    .spacing(8.)
                                    .child(
                                        Button::new()
                                            .ghost()
                                            .on_press(move |_| on_close.call(()))
                                            .text(t("oneclient.common.cancel")),
                                    )
                                    .child(
                                        Button::new()
                                            .primary()
                                            .enabled(!pending)
                                            .on_press({
                                                let submit = submit.clone();
                                                move |_| submit.call(())
                                            })
                                            .child(Icon::new(IconType::Key01).size(16.))
                                            .text(if pending {
                                                t("oneclient.components.ely_by_login.signing_in")
                                            } else {
                                                t("oneclient.components.ely_by_login.sign_in")
                                            }),
                                    ),
                            ),
                    ),
            )
    }
}

fn field(title: &str, input: TextInput) -> Element {
    rect()
        .vertical()
        .width(Size::fill())
        .spacing(6.)
        .child(
            label()
                .text(title.to_string())
                .font_size(text_size(11.))
                .font_weight(FontWeight::MEDIUM)
                .color(colors::fg_secondary()),
        )
        .child(input)
        .into_element()
}

fn message(icon: IconType, text: String, color: Color) -> Element {
    rect()
        .horizontal()
        .width(Size::fill())
        .content(Content::Flex)
        .cross_align(Alignment::Center)
        .spacing(6.)
        .child(Icon::new(icon).size(13.).color(color))
        .child(
            label()
                .text(text)
                .font_size(text_size(12.))
                .width(Size::flex(1.0))
                .color(color),
        )
        .into_element()
}
