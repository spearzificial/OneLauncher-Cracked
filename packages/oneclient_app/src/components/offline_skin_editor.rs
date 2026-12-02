use std::path::PathBuf;

use freya::prelude::*;
use uuid::Uuid;

use crate::components::{
    Button, Icon, IconType, PlayerModel, Segment, SegmentedControl, TextInput,
};
use crate::hooks::{delete_account_skin, import_ely_by_skin, save_account_skin};
use crate::i18n::t;
use crate::theme::{colors, rounded, text_size};
use crate::ui::border_all_color;

const MODEL_WIDTH_PX: f32 = 160.;
const MODEL_HEIGHT_PX: f32 = 264.;

#[derive(Clone, Copy, PartialEq)]
enum SkinSource {
    ElyBy,
    File,
}

/// Picks the skin an offline account wears in the launcher and in game, from
/// a PNG file or from any Ely.by player
#[derive(PartialEq)]
pub struct OfflineSkinEditor {
    pub id: Uuid,
    pub username: String,
    pub on_close: Option<EventHandler<()>>,
}

impl Component for OfflineSkinEditor {
    fn render(&self) -> impl IntoElement {
        let id = self.id;
        let username = self.username.clone();
        let source = use_state(|| SkinSource::File);
        let ely_name = use_state({
            let username = username.clone();
            move || username
        });
        let mut file = use_state(|| None::<PathBuf>);
        let slim = use_state(|| false);
        let mut busy = use_state(|| false);
        // (succeeded, message)
        let mut status = use_state(|| None::<(bool, String)>);

        let picked = *source.read();
        use_side_effect_with_deps(&picked, move |_| status.set(None));

        let apply = {
            let username = username.clone();
            move |_| {
                if *busy.peek() {
                    return;
                }
                let uuid = id.to_string();
                let account_name = username.clone();
                let request = match *source.peek() {
                    SkinSource::File => {
                        let Some(path) = file.peek().clone() else {
                            status.set(Some((false, t("oneclient.components.offline_skin.error.file").into())));
                            return;
                        };
                        Err((path, *slim.peek()))
                    }
                    SkinSource::ElyBy => {
                        let name = ely_name.peek().trim().to_string();
                        if name.is_empty() {
                            status.set(Some((false, t("oneclient.components.offline_skin.error.ely_by").into())));
                            return;
                        }
                        Ok(name)
                    }
                };
                busy.set(true);
                status.set(None);
                spawn(async move {
                    let result = match request {
                        Ok(ely) => import_ely_by_skin(&uuid, &account_name, &ely).await,
                        Err((path, slim)) => {
                            match crate::launcher::off_ui(async move { polyio::read(&path).await }).await {
                                Ok(png) => save_account_skin(&uuid, Some(&account_name), &png, slim).await,
                                Err(err) => Err(err.to_string()),
                            }
                        }
                    };
                    status.set(Some(match result {
                        Ok(()) => (true, t("oneclient.components.offline_skin.saved").into()),
                        Err(err) => (false, err),
                    }));
                    busy.set(false);
                });
            }
        };

        let reset = {
            let username = username.clone();
            move |_| {
                if *busy.peek() {
                    return;
                }
                let uuid = id.to_string();
                let account_name = username.clone();
                busy.set(true);
                spawn(async move {
                    let result = delete_account_skin(&uuid, Some(&account_name)).await;
                    status.set(Some(match result {
                        Ok(()) => (true, t("oneclient.components.offline_skin.reset_done").into()),
                        Err(err) => (false, err),
                    }));
                    busy.set(false);
                });
            }
        };

        let source_input = match picked {
            SkinSource::ElyBy => TextInput::new(ely_name)
                .placeholder(t("oneclient.components.offline_skin.ely_by_placeholder"))
                .width(Size::fill())
                .into_element(),
            SkinSource::File => {
                let chosen = file
                    .read()
                    .as_ref()
                    .and_then(|path| path.file_name())
                    .map(|name| name.to_string_lossy().to_string());
                rect()
                    .horizontal()
                    .width(Size::fill())
                    .content(Content::Flex)
                    .cross_align(Alignment::Center)
                    .spacing(10.)
                    .child(
                        Button::new()
                            .secondary()
                            .on_press(move |_| {
                                spawn(async move {
                                    if let Some(handle) = rfd::AsyncFileDialog::new()
                                        .set_title(t("oneclient.wardrobe.add_skin.dialog"))
                                        .add_filter(t("oneclient.wardrobe.add_skin.png_filter"), &["png"])
                                        .pick_file()
                                        .await
                                    {
                                        file.set(Some(handle.path().to_path_buf()));
                                    }
                                });
                            })
                            .child(Icon::new(IconType::Folder).size(14.))
                            .text(t("oneclient.wardrobe.add_skin.choose_file")),
                    )
                    .child(
                        label()
                            .text(chosen.unwrap_or_else(|| t("oneclient.wardrobe.add_skin.no_file").into()))
                            .width(Size::flex(1.0))
                            .max_lines(1)
                            .text_overflow(TextOverflow::Ellipsis)
                            .font_size(text_size(12.))
                            .color(colors::fg_secondary()),
                    )
                    .into_element()
            }
        };

        let note = match picked {
            SkinSource::ElyBy => t("oneclient.components.offline_skin.note.ely_by"),
            SkinSource::File => t("oneclient.components.offline_skin.note.file"),
        };
        let pending = *busy.read();

        rect()
            .horizontal()
            .width(Size::fill())
            .content(Content::Flex)
            .spacing(16.)
            .padding(Gaps::new_all(16.))
            .corner_radius(rounded(12.))
            .background(colors::page_elevated())
            .border(border_all_color(1., colors::component_border()))
            .child(
                rect()
                    .width(Size::px(MODEL_WIDTH_PX))
                    .height(Size::px(MODEL_HEIGHT_PX))
                    .center()
                    .overflow(Overflow::Clip)
                    .corner_radius(rounded(12.))
                    .background(colors::component_bg())
                    .border(border_all_color(1., colors::component_border()))
                    .child(
                        PlayerModel::new(id.to_string())
                            .yaw(-0.5)
                            .width(Size::fill())
                            .height(Size::fill()),
                    ),
            )
            .child(
                rect()
                    .vertical()
                    .width(Size::flex(1.0))
                    .spacing(12.)
                    .child(
                        rect()
                            .horizontal()
                            .width(Size::fill())
                            .content(Content::Flex)
                            .cross_align(Alignment::Center)
                            .child(
                                rect()
                                    .vertical()
                                    .width(Size::flex(1.0))
                                    .spacing(2.)
                                    .child(
                                        label()
                                            .text(t("oneclient.components.offline_skin.title"))
                                            .font_size(text_size(16.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .color(colors::fg_primary()),
                                    )
                                    .child(
                                        label()
                                            .text(username)
                                            .max_lines(1)
                                            .font_size(text_size(12.))
                                            .color(colors::fg_secondary()),
                                    ),
                            )
                            .maybe_child(self.on_close.clone().map(|close| {
                                Button::new()
                                    .secondary()
                                    .icon()
                                    .tooltip(t("oneclient.common.close"))
                                    .on_press(move |_| close.call(()))
                                    .child(Icon::new(IconType::XClose).size(14.))
                                    .into_element()
                            })),
                    )
                    .child(
                        SegmentedControl::new(source)
                            .segment(
                                Segment::new(SkinSource::File)
                                    .icon(IconType::Folder)
                                    .label(t("oneclient.wardrobe.add_skin.source.file")),
                            )
                            .segment(
                                Segment::new(SkinSource::ElyBy)
                                    .icon(IconType::Users01)
                                    .label(t("oneclient.components.offline_skin.source.ely_by")),
                            ),
                    )
                    .child(source_input)
                    // Ely.by says which model its skins use
                    .maybe_child((picked == SkinSource::File).then(|| {
                        SegmentedControl::new(slim)
                            .segment(Segment::new(false).label(t("oneclient.wardrobe.skins.classic")))
                            .segment(Segment::new(true).label(t("oneclient.wardrobe.skins.slim")))
                            .into_element()
                    }))
                    .child(
                        label()
                            .text(match &*status.read() {
                                Some((_, message)) => message.clone(),
                                None => note.to_string(),
                            })
                            .width(Size::fill())
                            .font_size(text_size(12.))
                            .color(match &*status.read() {
                                Some((false, _)) => colors::danger(),
                                _ => colors::fg_secondary(),
                            }),
                    )
                    .child(
                        rect()
                            .horizontal()
                            .width(Size::fill())
                            .main_align(Alignment::End)
                            .spacing(8.)
                            .child(
                                Button::new()
                                    .ghost()
                                    .enabled(!pending)
                                    .on_press(reset)
                                    .child(Icon::new(IconType::RefreshCcw02).size(14.))
                                    .text(t("oneclient.components.offline_skin.reset")),
                            )
                            .child(
                                Button::new()
                                    .primary()
                                    .enabled(!pending)
                                    .on_press(apply)
                                    .child(Icon::new(IconType::Brush01).size(14.))
                                    .text(if pending {
                                        t("oneclient.components.offline_skin.applying")
                                    } else {
                                        t("oneclient.components.offline_skin.apply")
                                    }),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use freya_testing::prelude::*;

    use super::*;

    fn editor() -> impl IntoElement {
        rect()
            .width(Size::px(700.))
            .height(Size::px(400.))
            .child(OfflineSkinEditor {
                id: Uuid::nil(),
                username: "steve".into(),
                on_close: None,
            })
    }

    fn label_area(test: &TestingRunner, text: &str) -> Option<freya::prelude::Area> {
        test.find(|node, element| {
            Label::try_downcast(element)
                .filter(|label| label.text.as_ref() == text)
                .map(|_| node.layout().area)
        })
    }

    // The 3D preview loads its skin through Tokio
    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Runtime::new().unwrap()
    }

    #[test]
    fn applying_without_a_file_explains_what_is_missing() {
        let rt = runtime();
        let _guard = rt.enter();
        let mut test = launch_test(editor);
        for _ in 0..4 {
            test.sync_and_update();
        }
        assert!(label_area(&test, "Use a 64×64 or 64×32 PNG skin.").is_some());

        let apply = label_area(&test, "Apply").expect("Apply button should be mounted");
        test.click_cursor((
            f64::from(apply.min_x() + apply.width() / 2.),
            f64::from(apply.min_y() + apply.height() / 2.),
        ));
        for _ in 0..4 {
            test.sync_and_update();
        }

        assert!(
            label_area(&test, "Choose a PNG file first.").is_some(),
            "pressing Apply with no file must say so"
        );
    }

    #[test]
    fn both_skin_sources_are_offered() {
        let rt = runtime();
        let _guard = rt.enter();
        let mut test = launch_test(editor);
        for _ in 0..4 {
            test.sync_and_update();
        }
        assert!(label_area(&test, "File").is_some());
        assert!(label_area(&test, "Ely.by player").is_some());
        assert!(label_area(&test, "Reset to default").is_some());
    }
}
