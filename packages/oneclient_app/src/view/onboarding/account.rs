use freya::prelude::*;
use freya::query::MutationStateData;
use oneclient_auth::MinecraftAccount;

use crate::components::{
    Avatar, Button, ElyByLoginDialog, Icon, IconType, TextInput, use_microsoft_login,
};
use crate::hooks::{
    AddOfflineAccountKeys, try_default_account, use_add_offline_account, use_current_account,
};
use crate::i18n::t;
use crate::routes::Route;
use crate::theme::{colors, text_size};
use crate::view::onboarding::{
    onboarding_illustration, onboarding_nav, onboarding_page, step_heading,
};

#[derive(PartialEq)]
pub struct OnboardingAccount;

impl Component for OnboardingAccount {
    fn render(&self) -> impl IntoElement {
        let account_query = use_current_account();
        let msa = use_microsoft_login();
        let add_offline = use_add_offline_account();
        let username = use_state(String::new);
        let mut show_ely_by = use_state(|| false);

        let offline_error = match &*add_offline.read().state() {
            MutationStateData::Settled { res: Err(err), .. } => Some(err.to_string()),
            _ => None,
        };

        let account = try_default_account(&account_query);
        let has_account = account.is_some();

        let content = rect()
            .vertical()
            .width(Size::fill())
            .spacing(24.)
            .child(step_heading(
                t("oneclient.onboarding.account.title"),
                t("oneclient.onboarding.account.subtitle"),
            ))
            .child(match &account {
                Some(account) => account_preview(account).into_element(),
                None => {
                    let start = msa.clone();
                    rect()
                        .vertical()
                        .width(Size::fill())
                        .spacing(24.)
                        .child(sign_in_card(
                            msa.pending,
                            msa.error.clone(),
                            move |_| start.start(),
                            move |_| show_ely_by.set(true),
                        ))
                        .child(offline_card(username, offline_error, move |_| {
                            add_offline.mutate(AddOfflineAccountKeys {
                                username: username.read().trim().to_string(),
                            });
                        }))
                        .into_element()
                }
            })
            .into_element();

        let page = onboarding_page(
            onboarding_illustration(IconType::OnboardingAccount),
            content,
            onboarding_nav(
                Some(Route::OnboardingLanguage {}),
                Route::OnboardingBundlePicker {},
                has_account,
            ),
        );

        rect()
            .width(Size::fill())
            .height(Size::fill())
            .child(page)
            .maybe_child(msa.popup())
            .maybe_child(show_ely_by.read().then(|| {
                ElyByLoginDialog {
                    login: None,
                    on_close: EventHandler::new(move |()| show_ely_by.set(false)),
                }
                .into_element()
            }))
    }
}

fn account_preview(account: &MinecraftAccount) -> impl IntoElement {
    rect()
        .horizontal()
        .width(Size::fill())
        .spacing(24.)
        .child(
            rect()
                .horizontal()
                .spacing(12.)
                .cross_align(Alignment::Center)
                .child(
                    Avatar::new(account.id.to_string())
                        .width(Size::px(48.))
                        .height(Size::px(48.)),
                )
                .child(
                    rect()
                        .vertical()
                        .spacing(4.)
                        .child(
                            label()
                                .text(account.username.clone())
                                .font_size(text_size(16.))
                                .font_weight(FontWeight::SEMI_BOLD)
                                .color(colors::fg_primary()),
                        )
                        .child(
                            label()
                                .text(account.id.to_string())
                                .font_size(text_size(12.))
                                .color(colors::fg_secondary()),
                        ),
                ),
        )
        .into_element()
}

fn sign_in_card(
    pending: bool,
    error: Option<String>,
    on_add: impl FnMut(Event<PressEventData>) + 'static,
    on_ely_by: impl FnMut(Event<PressEventData>) + 'static,
) -> impl IntoElement {
    rect()
        .vertical()
        .spacing(12.)
        .cross_align(Alignment::Start)
        .child(
            rect()
                .horizontal()
                .content(Content::wrap_spacing(8.))
                .spacing(8.)
                .child(
                    Button::new()
                        .primary()
                        .large()
                        .enabled(!pending)
                        .on_press(on_add)
                        .child(Icon::new(IconType::Globe01).size(16.))
                        .text(if pending {
                            t("oneclient.onboarding.account.signing_in")
                        } else {
                            t("oneclient.onboarding.account.add")
                        }),
                )
                .child(
                    Button::new()
                        .secondary()
                        .large()
                        .on_press(on_ely_by)
                        .child(Icon::new(IconType::Key01).size(16.))
                        .text(t("oneclient.onboarding.account.ely_by")),
                ),
        )
        .maybe_child(error.map(|message| {
            rect()
                .horizontal()
                .cross_align(Alignment::Center)
                .spacing(6.)
                .child(
                    Icon::new(IconType::AlertTriangle)
                        .size(13.)
                        .color(colors::danger()),
                )
                .child(
                    label()
                        .text(message)
                        .font_size(text_size(12.))
                        .color(colors::danger()),
                )
                .into_element()
        }))
        .into_element()
}

fn offline_card(
    username: State<String>,
    error: Option<String>,
    on_add: impl FnMut(Event<PressEventData>) + 'static,
) -> impl IntoElement {
    rect()
        .vertical()
        .width(Size::fill())
        .spacing(12.)
        .cross_align(Alignment::Start)
        .child(
            rect()
                .horizontal()
                .width(Size::fill())
                .content(Content::Flex)
                .spacing(8.)
                .cross_align(Alignment::Center)
                .child(
                    TextInput::new(username)
                        .width(Size::flex(1.0))
                        .placeholder(t(
                            "oneclient.settings.accounts.offline.username_placeholder",
                        )),
                )
                .child(
                    Button::new()
                        .secondary()
                        .large()
                        .on_press(on_add)
                        .child(Icon::new(IconType::Plus).size(16.))
                        .text(t("oneclient.settings.accounts.add_offline")),
                ),
        )
        .maybe_child(error.map(|message| {
            label()
                .text(message)
                .font_size(text_size(12.))
                .color(colors::danger())
                .into_element()
        }))
        .into_element()
}

#[cfg(test)]
mod tests {
    use freya_testing::prelude::*;

    use super::*;

    const CARD_WIDTH: f32 = 700.;

    fn card() -> impl IntoElement {
        let username = use_state(String::new);
        rect()
            .width(Size::px(CARD_WIDTH))
            .height(Size::px(300.))
            .child(offline_card(username, None, |_| {}))
    }

    #[test]
    fn add_offline_button_keeps_its_label_on_one_line() {
        let mut test = launch_test(card);
        for _ in 0..4 {
            test.sync_and_update();
        }

        let area = test
            .find(|node, element| {
                Label::try_downcast(element)
                    .filter(|label| label.text.as_ref() == "Add offline")
                    .map(|_| node.layout().area)
            })
            .expect("the Add offline button should be mounted");

        assert!(
            area.height() < 40.,
            "label wrapped onto several lines, height={}",
            area.height()
        );
        assert!(
            area.max_x() <= CARD_WIDTH,
            "label overflows the card, right edge={}",
            area.max_x()
        );
    }
}
