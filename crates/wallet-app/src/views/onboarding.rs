//! Welcome / create / import / unlock screens.

use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use wallet_core::i18n::{t, tf};
use wallet_core::service::WalletService;
use wallet_core::WalletError;
use zeroize::Zeroizing;

use crate::app::{CreateFlow, CreateStep, WalletApp};
use crate::theme;
use crate::widgets::*;

fn screen_shell() -> Stateful<Div> {
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .size_full()
        .p_8()
        .id("auth-scroll")
        .overflow_y_scroll()
}

fn heading_row(
    title: &'static str,
    back_id: &'static str,
    on_back: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_3()
        .w_full()
        .child(small_button(back_id, t("← 返回"), true).on_click(on_back))
        .child(page_title(title))
}

/// Word cell that shares the row width evenly (4 columns per row).
fn word_cell(idx: usize, word: &str) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_1()
        .min_w(px(0.))
        .px(px(10.))
        .py(px(9.))
        .bg(rgb(theme::INPUT_BG))
        .border_1()
        .border_color(rgb(theme::BORDER))
        .rounded(px(8.))
        .child(faint(format!("{:02}", idx + 1)))
        .child(mono(word.to_string()))
}

/// Three-step progress indicator shown while creating a wallet.
fn step_indicator(current: usize) -> Div {
    let steps = ["1 生成助记词", "2 备份确认", "3 设置密码"];
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .children(steps.into_iter().enumerate().map(|(i, label)| {
            let (bg, fg, border) = if i == current {
                (theme::ACCENT_SOFT, theme::ACCENT_TEXT, theme::ACCENT_BORDER)
            } else if i < current {
                (theme::GREEN_SOFT, theme::GREEN_TEXT, theme::GREEN_BORDER)
            } else {
                (theme::CARD, theme::TEXT_FAINT, theme::BORDER)
            };
            div()
                .flex()
                .items_center()
                .px(px(10.))
                .py(px(5.))
                .rounded(px(8.))
                .bg(rgb(bg))
                .border_1()
                .border_color(rgb(border))
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(fg))
                .child(t(label))
                .into_any_element()
        }))
}

impl WalletApp {
    // -----------------------------------------------------------------
    // Handlers
    // -----------------------------------------------------------------

    pub(crate) fn begin_create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.auth_screen = crate::app::AuthScreen::Create;
        self.create_flow = None;
        self.auth_error = None;
        self.auth_busy = false;
        self.create_word_count = 12;
        self.clear_input(&self.passphrase_input, window, cx);
        self.clear_input(&self.create_pw_input, window, cx);
        self.clear_input(&self.create_pw2_input, window, cx);
        cx.notify();
    }

    pub(crate) fn begin_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.auth_screen = crate::app::AuthScreen::Import;
        self.import_preview = None;
        self.auth_error = None;
        self.auth_busy = false;
        self.clear_input(&self.phrase_input, window, cx);
        self.clear_input(&self.import_passphrase_input, window, cx);
        self.clear_input(&self.import_pw_input, window, cx);
        self.clear_input(&self.import_pw2_input, window, cx);
        cx.notify();
    }

    pub(crate) fn back_to_welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.auth_busy {
            return;
        }
        self.auth_screen = crate::app::AuthScreen::Welcome;
        self.create_flow = None;
        self.import_preview = None;
        self.auth_error = None;
        self.reset_confirm = false;
        self.clear_auth_inputs(window, cx);
        cx.notify();
    }

    pub(crate) fn set_word_count(&mut self, count: usize, cx: &mut Context<Self>) {
        self.create_word_count = count;
        cx.notify();
    }

    pub(crate) fn generate_phrase(&mut self, cx: &mut Context<Self>) {
        if self.auth_busy {
            return;
        }
        let wc = self.create_word_count;
        match WalletService::generate_mnemonic(wc) {
            Ok(m) => {
                let pass = Zeroizing::new(self.read_input(&self.passphrase_input, cx));
                let positions = if wc == 12 {
                    [2usize, 6, 10]
                } else {
                    [3usize, 11, 19]
                };
                self.create_flow = Some(CreateFlow {
                    word_count: wc,
                    mnemonic: m,
                    passphrase: pass,
                    step: CreateStep::Phrase,
                    confirm_positions: positions,
                    confirmed: false,
                });
                self.auth_error = None;
            }
            Err(e) => self.auth_error = Some(e.to_string()),
        }
        cx.notify();
    }

    pub(crate) fn create_to_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(flow) = self.create_flow.as_mut() {
            flow.step = CreateStep::Confirm;
            self.auth_error = None;
            for input in &self.confirm_inputs {
                self.clear_input(input, window, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn create_back_to_phrase(&mut self, cx: &mut Context<Self>) {
        if let Some(flow) = self.create_flow.as_mut() {
            flow.step = CreateStep::Phrase;
            self.auth_error = None;
        }
        cx.notify();
    }

    pub(crate) fn create_back_to_confirm(&mut self, cx: &mut Context<Self>) {
        if let Some(flow) = self.create_flow.as_mut() {
            if flow.step == CreateStep::Password {
                flow.step = CreateStep::Confirm;
                self.auth_error = None;
            }
        }
        cx.notify();
    }

    /// Continue from the confirm step to the password step when the backup
    /// check was already passed (the confirm inputs were wiped after submit).
    pub(crate) fn create_continue_after_confirm(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let can_continue = self
            .create_flow
            .as_ref()
            .map(|flow| flow.confirmed && flow.step == CreateStep::Confirm)
            .unwrap_or(false);
        if !can_continue {
            return;
        }
        if let Some(flow) = self.create_flow.as_mut() {
            flow.step = CreateStep::Password;
        }
        self.auth_error = None;
        self.clear_input(&self.create_pw_input, window, cx);
        self.clear_input(&self.create_pw2_input, window, cx);
        cx.notify();
    }

    pub(crate) fn create_check_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(flow) = self.create_flow.as_ref() else {
            return;
        };
        let words: Vec<String> = flow
            .mnemonic
            .split_whitespace()
            .map(|w| w.to_lowercase())
            .collect();
        let positions = flow.confirm_positions;
        for (i, pos) in positions.iter().enumerate() {
            let ans = self
                .read_input(&self.confirm_inputs[i], cx)
                .trim()
                .to_lowercase();
            let expected = words.get(*pos).cloned().unwrap_or_default();
            if ans.is_empty() || ans != expected {
                self.auth_error = Some(tf(
                    "第 {} 个单词不正确，请核对助记词后重试",
                    &[&(pos + 1).to_string()],
                ));
                cx.notify();
                return;
            }
        }
        if let Some(flow) = self.create_flow.as_mut() {
            flow.confirmed = true;
            flow.step = CreateStep::Password;
        }
        self.auth_error = None;
        self.clear_input(&self.create_pw_input, window, cx);
        self.clear_input(&self.create_pw2_input, window, cx);
        cx.notify();
    }

    pub(crate) fn create_submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.auth_busy {
            return;
        }
        let Some(flow) = self.create_flow.as_ref() else {
            return;
        };
        if flow.step != CreateStep::Password {
            return;
        }
        let password = Zeroizing::new(self.read_input(&self.create_pw_input, cx));
        let password_confirm = Zeroizing::new(self.read_input(&self.create_pw2_input, cx));
        if password.chars().count() < 8 {
            self.auth_error = Some(t("密码至少需要 8 位").into());
            cx.notify();
            return;
        }
        if password.as_str() != password_confirm.as_str() {
            self.auth_error = Some(t("两次输入的密码不一致").into());
            cx.notify();
            return;
        }
        let Some(flow) = self.create_flow.take() else {
            return;
        };
        let mnemonic = flow.mnemonic.clone();
        let passphrase = flow.passphrase.clone();

        // Wipe secrets from inputs immediately.
        self.clear_auth_inputs(window, cx);

        self.auth_busy = true;
        self.auth_error = None;
        cx.notify();

        let task = self.service.create_wallet(mnemonic, passphrase, password);
        cx.spawn_in(window, async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err(WalletError::other(t("后台任务已取消"))));
            let _ = this.update_in(cx, |this, window, cx| {
                this.auth_busy = false;
                match result {
                    Ok(()) => this.enter_main(window, cx),
                    Err(e) => {
                        this.auth_error = Some(e.to_string());
                        this.create_flow = Some(flow);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn import_preview_click(&mut self, cx: &mut Context<Self>) {
        if self.auth_busy {
            return;
        }
        let phrase = Zeroizing::new(self.read_input(&self.phrase_input, cx));
        let pass = Zeroizing::new(self.read_input(&self.import_passphrase_input, cx));
        match WalletService::preview_wallet(phrase.as_str(), pass.as_str()) {
            Ok(preview) => {
                self.import_preview = Some(preview);
                self.auth_error = None;
            }
            Err(e) => {
                self.import_preview = None;
                self.auth_error = Some(e.to_string());
            }
        }
        cx.notify();
    }

    pub(crate) fn import_submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.auth_busy {
            return;
        }
        let Some(prev) = self.import_preview.as_ref() else {
            self.auth_error = Some(t("请先点击「校验并预览地址」确认助记词正确").into());
            cx.notify();
            return;
        };
        // The phrase/passphrase inputs stay editable after previewing; re-derive
        // and make sure what will be saved is exactly what the user previewed.
        let phrase = Zeroizing::new(self.read_input(&self.phrase_input, cx));
        let pass = Zeroizing::new(self.read_input(&self.import_passphrase_input, cx));
        let preview_ok = matches!(
            WalletService::preview_wallet(phrase.as_str(), pass.as_str()),
            Ok(p) if p == *prev
        );
        if !preview_ok {
            self.import_preview = None;
            self.auth_error =
                Some(t("助记词或 passphrase 已修改，请重新点击「校验并预览地址」后确认").into());
            cx.notify();
            return;
        }
        let password = Zeroizing::new(self.read_input(&self.import_pw_input, cx));
        let password_confirm = Zeroizing::new(self.read_input(&self.import_pw2_input, cx));
        if password.chars().count() < 8 {
            self.auth_error = Some(t("密码至少需要 8 位").into());
            cx.notify();
            return;
        }
        if password.as_str() != password_confirm.as_str() {
            self.auth_error = Some(t("两次输入的密码不一致").into());
            cx.notify();
            return;
        }

        // Keep the phrase/passphrase inputs until creation succeeds so that a
        // failed attempt can be retried; `enter_main` wipes them on success.
        self.clear_input(&self.import_pw_input, window, cx);
        self.clear_input(&self.import_pw2_input, window, cx);

        self.auth_busy = true;
        self.auth_error = None;
        cx.notify();

        let task = self.service.create_wallet(phrase, pass, password);
        cx.spawn_in(window, async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err(WalletError::other(t("后台任务已取消"))));
            let _ = this.update_in(cx, |this, window, cx| {
                this.auth_busy = false;
                match result {
                    Ok(()) => this.enter_main(window, cx),
                    Err(e) => {
                        this.auth_error = Some(e.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn submit_unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.auth_busy {
            return;
        }
        let password = Zeroizing::new(self.read_input(&self.unlock_pw_input, cx));
        self.clear_input(&self.unlock_pw_input, window, cx);
        if password.is_empty() {
            self.auth_error = Some(t("请输入密码").into());
            cx.notify();
            return;
        }
        self.auth_busy = true;
        self.auth_error = None;
        cx.notify();
        let task = self.service.unlock(password);
        cx.spawn_in(window, async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err(WalletError::other(t("后台任务已取消"))));
            let _ = this.update_in(cx, |this, window, cx| {
                this.auth_busy = false;
                match result {
                    Ok(()) => this.enter_main(window, cx),
                    Err(e) => {
                        this.auth_error = Some(e.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn request_reset(&mut self, cx: &mut Context<Self>) {
        self.reset_confirm = true;
        self.auth_error = None;
        cx.notify();
    }

    pub(crate) fn cancel_reset(&mut self, cx: &mut Context<Self>) {
        self.reset_confirm = false;
        cx.notify();
    }

    pub(crate) fn confirm_reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.service.reset_wallet() {
            Ok(()) => {
                self.reset_confirm = false;
                self.auth_error = None;
                self.auth_screen = crate::app::AuthScreen::Welcome;
                self.clear_input(&self.unlock_pw_input, window, cx);
                self.notify_toast(t("已删除本地密钥，请使用助记词重新导入"), false, cx);
            }
            Err(e) => {
                self.auth_error = Some(e.to_string());
                cx.notify();
            }
        }
    }

    // -----------------------------------------------------------------
    // Rendering
    // -----------------------------------------------------------------

    pub(crate) fn render_welcome(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        screen_shell()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .w(px(480.))
                    .p_8()
                    .bg(rgb(theme::CARD))
                    .border_1()
                    .border_color(rgb(theme::BORDER))
                    .rounded(px(18.))
                    .shadow_lg()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_4()
                            .child(brand_mark(52.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_3xl()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(theme::TEXT))
                                            .child("GPWallet"),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .gap_2()
                                            .child(badge("BTC", theme::BTC_SOFT, theme::BTC))
                                            .child(badge("EVM", theme::EVM_SOFT, theme::EVM_TEXT))
                                            .child(badge("SOL", theme::SOL_SOFT, theme::SOL_TEXT)),
                                    ),
                            ),
                    )
                    .child(muted(t(
                        "本地加密的多链桌面钱包，支持 Bitcoin、EVM 与 Solana 网络的收款与付款。",
                    )))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .mt_2()
                            .child(
                                primary_button("welcome-create", t("创建新钱包"), true)
                                    .w_full()
                                    .h(px(44.))
                                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                        this.begin_create(window, cx)
                                    })),
                            )
                            .child(
                                secondary_button("welcome-import", t("导入助记词"), true)
                                    .w_full()
                                    .h(px(44.))
                                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                        this.begin_import(window, cx)
                                    })),
                            ),
                    )
                    .child(faint(t(
                        "助记词与私钥仅保存在本机，使用 Argon2id + AES-256-GCM 加密。GPWallet 不会上传您的密钥。",
                    ))),
            )
            .into_any_element()
    }

    pub(crate) fn render_create(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let current_step = match self.create_flow.as_ref().map(|f| f.step) {
            None | Some(CreateStep::Phrase) => 0,
            Some(CreateStep::Confirm) => 1,
            Some(CreateStep::Password) => 2,
        };
        let mut root = screen_shell().child(
            div()
                .flex()
                .flex_col()
                .gap_4()
                .w(px(620.))
                .child(heading_row(
                    t("创建新钱包"),
                    "create-back",
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.back_to_welcome(window, cx)
                    }),
                ))
                .child(step_indicator(current_step)),
        );

        if self.create_flow.is_none() {
            root = root.child(
                card()
                    .child(section_title(t("1. 选择助记词长度")))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(
                                chip("wc-12", t("12 个单词"), self.create_word_count == 12, theme::ACCENT)
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.set_word_count(12, cx)
                                    })),
                            )
                            .child(
                                chip("wc-24", t("24 个单词"), self.create_word_count == 24, theme::ACCENT)
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.set_word_count(24, cx)
                                    })),
                            ),
                    )
                    .child(section_title(t("2. 可选：设置 BIP39 passphrase")))
                    .child(Input::new(&self.passphrase_input).mask_toggle().w_full())
                    .child(warn_box(t(
                        "passphrase 相当于第 25 个单词：请务必牢记并单独备份。遗失 passphrase 后，仅凭助记词无法恢复此钱包。",
                    )))
                    .when_some(self.auth_error.as_deref(), |d, e| d.child(error_box(e)))
                    .child(
                        div().flex().flex_row().justify_end().child(
                            primary_button("create-gen", t("生成助记词"), !self.auth_busy)
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.generate_phrase(cx)
                                })),
                        ),
                    ),
            );
        } else if let Some(flow) = self.create_flow.as_ref() {
            match flow.step {
                CreateStep::Phrase => {
                    let words: Vec<&str> = flow.mnemonic.split_whitespace().collect();
                    let word_rows: Vec<Vec<(usize, &str)>> = words
                        .iter()
                        .enumerate()
                        .collect::<Vec<_>>()
                        .chunks(4)
                        .map(|c| c.iter().map(|(i, w)| (*i, **w)).collect())
                        .collect();
                    let phrase_for_copy = flow.mnemonic.to_string();
                    let has_passphrase = !flow.passphrase.is_empty();
                    let passphrase_for_copy = if has_passphrase {
                        flow.passphrase.to_string()
                    } else {
                        String::new()
                    };

                    let mut c = card()
                        .child(section_title(tf(
                            "助记词（{} 个单词）· 请按顺序抄写并离线保存",
                            &[&flow.word_count.to_string()],
                        )))
                        .child(warn_box(t(
                            "任何人获得这些单词（及 passphrase）即可完全控制您的资产。请勿截图、拍照或发送给他人。",
                        )))
                        .child(
                            div().flex().flex_col().gap_2().children(word_rows.into_iter().map(|row| {
                                div().flex().flex_row().gap_2().children(row.into_iter().map(|(i, w)| {
                                    word_cell(i, w).into_any_element()
                                }))
                            })),
                        );
                    if has_passphrase {
                        c = c.child(section_title(t("Passphrase（第 25 词）"))).child(
                            surface_box()
                                .child(mono(passphrase_for_copy.clone()))
                                .child(faint(t(
                                    "请与助记词分开妥善备份，恢复钱包时需要一并输入。",
                                ))),
                        );
                    }
                    c = c
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap_2()
                                .child(small_button("copy-phrase", t("复制助记词"), true).on_click(
                                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        let text = phrase_for_copy.clone();
                                        this.copy_sensitive(&text, t("助记词"), cx);
                                    }),
                                ))
                                .when(has_passphrase, |d| {
                                    d.child(
                                        small_button("copy-passphrase", t("复制 passphrase"), true)
                                            .on_click(cx.listener(
                                                move |this, _: &ClickEvent, _, cx| {
                                                    let text = passphrase_for_copy.clone();
                                                    this.copy_sensitive(&text, t("助记词口令"), cx);
                                                },
                                            )),
                                    )
                                }),
                        )
                        .child(
                            action_row()
                                .child(secondary_button("create-cancel", t("取消"), true).on_click(
                                    cx.listener(|this, _: &ClickEvent, window, cx| {
                                        this.back_to_welcome(window, cx)
                                    }),
                                ))
                                .child(
                                    primary_button("create-next", t("我已安全备份，下一步"), true)
                                        .on_click(cx.listener(
                                            |this, _: &ClickEvent, window, cx| {
                                                this.create_to_confirm(window, cx)
                                            },
                                        )),
                                ),
                        );
                    root = root.child(c);
                }
                CreateStep::Confirm => {
                    if flow.confirmed {
                        let c = card()
                            .child(section_title(t("备份确认已完成")))
                            .child(muted(t("您已确认助记词备份，可直接继续设置本地解锁密码。")))
                            .when_some(self.auth_error.as_deref(), |d, e| d.child(error_box(e)))
                            .child(
                                action_row()
                                    .child(
                                        secondary_button("confirm-back", t("上一步"), true)
                                            .on_click(cx.listener(
                                                |this, _: &ClickEvent, _, cx| {
                                                    this.create_back_to_phrase(cx)
                                                },
                                            )),
                                    )
                                    .child(
                                        primary_button("confirm-continue", t("下一步"), true)
                                            .on_click(cx.listener(
                                                |this, _: &ClickEvent, window, cx| {
                                                    this.create_continue_after_confirm(window, cx)
                                                },
                                            )),
                                    ),
                            );
                        root = root.child(c);
                    } else {
                        let positions = flow.confirm_positions;
                        let mut c =
                            card().child(section_title(t("确认备份：请按位置输入对应的单词")));
                        for (i, pos) in positions.iter().enumerate() {
                            c = c
                                .child(field_label(tf("第 {} 个单词", &[&(pos + 1).to_string()])))
                                .child(Input::new(&self.confirm_inputs[i]).w_full());
                        }
                        c = c
                            .when_some(self.auth_error.as_deref(), |d, e| d.child(error_box(e)))
                            .child(
                                action_row()
                                    .child(
                                        secondary_button("confirm-back", t("上一步"), true)
                                            .on_click(cx.listener(
                                                |this, _: &ClickEvent, _, cx| {
                                                    this.create_back_to_phrase(cx)
                                                },
                                            )),
                                    )
                                    .child(
                                        primary_button("confirm-check", t("确认"), true).on_click(
                                            cx.listener(|this, _: &ClickEvent, window, cx| {
                                                this.create_check_confirm(window, cx)
                                            }),
                                        ),
                                    ),
                            );
                        root = root.child(c);
                    }
                }
                CreateStep::Password => {
                    let busy = self.auth_busy;
                    let c = card()
                        .child(section_title(t("设置本地解锁密码")))
                        .child(muted(t(
                            "密码用于在本机加密保存助记词，至少 8 位。请勿与其他网站使用相同密码；GPWallet 无法帮您找回密码。",
                        )))
                        .child(field_label(t("密码")))
                        .child(Input::new(&self.create_pw_input).mask_toggle().w_full())
                        .child(field_label(t("确认密码")))
                        .child(Input::new(&self.create_pw2_input).mask_toggle().w_full())
                        .when_some(self.auth_error.as_deref(), |d, e| d.child(error_box(e)))
                        .child(
                            action_row()
                                .child(
                                    secondary_button("pw-back", t("上一步"), !busy).on_click(cx.listener(
                                        |this, _: &ClickEvent, _, cx| {
                                            if !this.auth_busy {
                                                this.create_back_to_confirm(cx);
                                            }
                                        },
                                    )),
                                )
                                .child(
                                    primary_button(
                                        "create-submit",
                                        if busy { t("正在加密保存…") } else { t("创建钱包") },
                                        !busy,
                                    )
                                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                        this.create_submit(window, cx)
                                    })),
                                ),
                        );
                    root = root.child(c);
                }
            }
        }
        root.into_any_element()
    }

    pub(crate) fn render_import(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.auth_busy;
        let mut c = card()
            .shadow_lg()
            .child(section_title(t("输入助记词")))
            .child(Input::new(&self.phrase_input).w_full())
            .child(section_title(t("可选：BIP39 passphrase")))
            .child(
                Input::new(&self.import_passphrase_input)
                    .mask_toggle()
                    .w_full(),
            )
            .when_some(self.auth_error.as_deref(), |d, e| d.child(error_box(e)))
            .child(div().flex().flex_row().justify_end().child(
                secondary_button("import-preview", t("校验并预览地址"), !busy).on_click(
                    cx.listener(|this, _: &ClickEvent, _, cx| this.import_preview_click(cx)),
                ),
            ));

        if let Some(p) = &self.import_preview {
            c = c
                .child(section_title(t("派生地址预览（请核对）")))
                .child(
                    surface_box()
                        .child(faint(t("EVM 地址（ETH / BSC 通用）")))
                        .child(mono(p.evm_address.clone()))
                        .child(faint(t("Bitcoin 主网 · P2WPKH（bc1q…）")))
                        .child(mono(p.btc_p2wpkh_mainnet.clone()))
                        .child(faint(t("Bitcoin 主网 · P2TR（bc1p…）")))
                        .child(mono(p.btc_p2tr_mainnet.clone()))
                        .child(faint(t("Solana 地址（m/44'/501'/0'/0'）")))
                        .child(mono(p.sol_address.clone())),
                )
                .child(info_box(t(
                    "请确认以上地址与您原钱包中显示的一致（若使用了 passphrase，地址也会不同）。",
                )))
                .child(section_title(t("设置本地解锁密码")))
                .child(field_label(t("密码（至少 8 位）")))
                .child(Input::new(&self.import_pw_input).mask_toggle().w_full())
                .child(field_label(t("确认密码")))
                .child(Input::new(&self.import_pw2_input).mask_toggle().w_full())
                .child(
                    div().flex().flex_row().justify_end().child(
                        primary_button(
                            "import-submit",
                            if busy {
                                t("正在加密保存…")
                            } else {
                                t("导入并保存")
                            },
                            !busy,
                        )
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, window, cx| this.import_submit(window, cx),
                        )),
                    ),
                );
        } else {
            c = c.child(faint(t(
                "支持 12 或 24 个英文单词。点击「校验并预览地址」后，请核对派生地址再设置密码导入。",
            )));
        }

        screen_shell()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .w(px(620.))
                    .child(heading_row(
                        t("导入助记词"),
                        "import-back",
                        cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.back_to_welcome(window, cx)
                        }),
                    ))
                    .child(c),
            )
            .into_any_element()
    }

    pub(crate) fn render_unlock(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let busy = self.auth_busy;
        let mut c = card()
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(page_title(t("解锁钱包")))
                    .child(badge(t("已加密"), theme::GREEN_SOFT, theme::GREEN_TEXT)),
            )
            .child(muted(t("输入本地密码以解密助记词并解锁钱包。")))
            .child(Input::new(&self.unlock_pw_input).mask_toggle().w_full())
            .when_some(self.auth_error.as_deref(), |d, e| d.child(error_box(e)))
            .child(
                primary_button(
                    "unlock-btn",
                    if busy {
                        t("正在解锁…")
                    } else {
                        t("解锁")
                    },
                    !busy,
                )
                .w_full()
                .h(px(42.))
                .on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.submit_unlock(window, cx)),
                ),
            );

        if self.reset_confirm {
            c = c
                .child(warn_box(t(
                    "重置将删除本机加密密钥文件。您必须拥有助记词（及 passphrase）才能重新导入并恢复钱包。设置与发送记录会保留。",
                )))
                .child(
                    action_row()
                        .child(
                            secondary_button("reset-cancel", t("取消"), !busy).on_click(cx.listener(
                                |this, _: &ClickEvent, _, cx| this.cancel_reset(cx),
                            )),
                        )
                        .child(
                            danger_button("reset-confirm", t("确认删除本地密钥"), !busy).on_click(
                                cx.listener(|this, _: &ClickEvent, window, cx| {
                                    this.confirm_reset(window, cx)
                                }),
                            ),
                        ),
                );
        } else {
            c =
                c.child(div().flex().flex_row().justify_end().child(
                    small_button("reset-link", t("忘记密码？重置钱包"), !busy).on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| this.request_reset(cx)),
                    ),
                ));
        }

        screen_shell()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .w(px(460.))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .gap_3()
                            .child(brand_mark(40.))
                            .child(
                                div()
                                    .text_2xl()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child("GPWallet"),
                            )
                            .child(badge("BTC", theme::BTC_SOFT, theme::BTC))
                            .child(badge("EVM", theme::EVM_SOFT, theme::EVM_TEXT)),
                    )
                    .child(c),
            )
            .into_any_element()
    }
}
