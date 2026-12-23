//! Main application shell: top bar, sidebar navigation, content dispatch and overlays.

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::*;
use wallet_core::btc::BtcNetwork;
use wallet_core::evm::EvmChain;
use wallet_core::history::ChainKind;
use wallet_core::i18n::{self, t, Lang};

use crate::app::{Tab, WalletApp};
use crate::theme;
use crate::widgets::*;

impl WalletApp {
    pub(crate) fn select_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        match tab {
            Tab::Btc => {
                if self.btc_accounts.is_empty() {
                    self.load_btc_accounts(cx);
                }
                if self.btc_balances.is_none() && !self.btc_loading {
                    self.refresh_btc(cx);
                }
            }
            Tab::Evm => {
                if self.evm_assets.is_none() && !self.evm_loading {
                    self.refresh_evm(cx);
                }
            }
            Tab::Solana => {
                if self.sol_assets.is_none() && !self.sol_loading {
                    self.refresh_sol(cx);
                }
            }
            Tab::History => {
                self.history = self.service.history();
                // Only hit the network when there is something left to track.
                if self.history.iter().any(|r| r.needs_refresh()) {
                    self.refresh_history(cx);
                }
            }
            Tab::Settings => {
                self.settings_chain = self.evm_chain;
                self.rpc_info = Some(self.service.evm_rpc_info(self.settings_chain));
                self.rpc_probes = None;
                self.rpc_err = None;
            }
        }
        cx.notify();
    }

    pub(crate) fn set_btc_network(&mut self, net: BtcNetwork, cx: &mut Context<Self>) {
        if self.btc_network == net {
            return;
        }
        self.service.set_selected_btc_network(net);
        self.btc_network = net;
        self.btc_balances = None;
        self.btc_balances_err = None;
        self.btc_fees = None;
        self.btc_fees_err = None;
        self.load_btc_accounts(cx);
        self.refresh_btc(cx);
        cx.notify();
    }

    pub(crate) fn set_evm_chain(&mut self, chain: EvmChain, cx: &mut Context<Self>) {
        if self.evm_chain == chain {
            return;
        }
        self.service.set_selected_evm_chain(chain);
        self.evm_chain = chain;
        self.evm_assets = None;
        self.evm_err = None;
        self.evm_fees = None;
        self.evm_fees_err = None;
        self.evm_fees_seq += 1;
        self.evm_seq += 1;
        self.refresh_evm(cx);
        cx.notify();
    }

    pub(crate) fn set_history_filter(&mut self, filter: Option<ChainKind>, cx: &mut Context<Self>) {
        self.history_filter = filter;
        cx.notify();
    }

    pub(crate) fn refresh_current(&mut self, cx: &mut Context<Self>) {
        match self.tab {
            Tab::Btc => self.refresh_btc(cx),
            Tab::Evm => self.refresh_evm(cx),
            Tab::Solana => self.refresh_sol(cx),
            Tab::History => self.refresh_history(cx),
            Tab::Settings => {
                self.reload_rpc_info(cx);
            }
        }
    }

    fn nav_item(
        &self,
        id: &'static str,
        label: &'static str,
        accent: u32,
        tab: Tab,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let active = self.tab == tab;
        let active_bg = rgba((theme::ACCENT << 8) | 0x2e);
        div()
            .id(id)
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .h(px(40.))
            .px(px(12.))
            .rounded(px(9.))
            .bg(if active {
                active_bg
            } else {
                rgb(theme::SIDEBAR)
            })
            .border_1()
            .border_color(rgb(if active {
                theme::ACCENT_BORDER
            } else {
                theme::SIDEBAR
            }))
            .text_color(rgb(if active { theme::TEXT } else { theme::TEXT_DIM }))
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            })
            .cursor_pointer()
            .hover(move |s| {
                s.bg(if active {
                    active_bg
                } else {
                    rgb(theme::CARD_HOVER)
                })
            })
            .child(dot(accent, 8.))
            .child(label)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_tab(tab, cx)))
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .justify_between()
            .w(px(220.))
            .flex_none()
            .h_full()
            .px(px(14.))
            .py(px(18.))
            .gap_4()
            .bg(rgb(theme::SIDEBAR))
            .border_r_1()
            .border_color(rgb(theme::BORDER))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_3()
                            .px(px(4.))
                            .child(brand_mark(34.))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(rgb(theme::TEXT))
                                            .child("GPWallet"),
                                    )
                                    .child(faint(t("多链桌面钱包"))),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .px(px(8.))
                                    .pb(px(4.))
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT_FAINT))
                                    .child(t("导航")),
                            )
                            .child(self.nav_item("nav-btc", "Bitcoin", theme::BTC, Tab::Btc, cx))
                            .child(self.nav_item(
                                "nav-evm",
                                t("EVM 网络"),
                                theme::EVM,
                                Tab::Evm,
                                cx,
                            ))
                            .child(self.nav_item(
                                "nav-sol",
                                "Solana",
                                theme::SOL,
                                Tab::Solana,
                                cx,
                            ))
                            .child(self.nav_item(
                                "nav-history",
                                t("发送记录"),
                                theme::ACCENT,
                                Tab::History,
                                cx,
                            ))
                            .child(self.nav_item(
                                "nav-settings",
                                t("设置"),
                                theme::TEXT_FAINT,
                                Tab::Settings,
                                cx,
                            )),
                    ),
            )
            .child(
                div().flex().flex_col().gap_2().child(divider()).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .px(px(4.))
                        .child(faint("GPWallet v0.1.0"))
                        .child(faint(t("本地加密存储 · 密钥不上传"))),
                ),
            )
    }

    fn render_top_bar(&self, _window: &mut Window, cx: &mut Context<Self>) -> Div {
        let badge: AnyElement = match self.tab {
            Tab::Btc => {
                let net = self.btc_network;
                if net.is_testnet() {
                    badge(
                        t("Bitcoin Testnet4 · 测试网"),
                        theme::GREEN_SOFT,
                        theme::GREEN_TEXT,
                    )
                    .into_any_element()
                } else {
                    badge(t("Bitcoin Mainnet · 主网"), theme::BTC_SOFT, theme::BTC)
                        .into_any_element()
                }
            }
            Tab::Evm => {
                let chain = self.evm_chain;
                let label = format!(
                    "{} · {}",
                    t(chain.short_label()),
                    t(if chain.is_testnet() {
                        "测试网"
                    } else {
                        "主网"
                    })
                );
                if chain.is_testnet() {
                    badge(label, theme::GREEN_SOFT, theme::GREEN_TEXT).into_any_element()
                } else {
                    badge(label, theme::EVM_SOFT, theme::EVM_TEXT).into_any_element()
                }
            }
            Tab::Solana => {
                let net = self.sol_network;
                let label = format!(
                    "{} · {}",
                    t(net.short_label()),
                    t(if net.is_testnet() {
                        "测试网"
                    } else {
                        "主网"
                    })
                );
                if net.is_testnet() {
                    badge(label, theme::GREEN_SOFT, theme::GREEN_TEXT).into_any_element()
                } else {
                    badge(label, theme::SOL_SOFT, theme::SOL_TEXT).into_any_element()
                }
            }
            Tab::History => {
                badge(t("本地发送记录"), theme::ACCENT_SOFT, theme::ACCENT_TEXT).into_any_element()
            }
            Tab::Settings => {
                badge(t("设置"), theme::CARD_HOVER, theme::TEXT_DIM).into_any_element()
            }
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .h(px(60.))
            .flex_none()
            .px(px(24.))
            .bg(rgb(theme::SURFACE))
            .border_b_1()
            .border_color(rgb(theme::BORDER))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(dot(theme::GREEN, 8.))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(theme::TEXT_DIM))
                                    .child(t("已解锁")),
                            ),
                    )
                    .child(div().w(px(1.)).h(px(18.)).bg(rgb(theme::BORDER)))
                    .child(badge),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        chip(
                            "top-lang-zh",
                            Lang::Zh.native_name(),
                            i18n::current() == Lang::Zh,
                            theme::ACCENT,
                        )
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, window, cx| {
                                this.set_language(Lang::Zh, window, cx)
                            },
                        )),
                    )
                    .child(
                        chip(
                            "top-lang-en",
                            Lang::En.native_name(),
                            i18n::current() == Lang::En,
                            theme::ACCENT,
                        )
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, window, cx| {
                                this.set_language(Lang::En, window, cx)
                            },
                        )),
                    )
                    .child(small_button("top-refresh", t("刷新"), true).on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| this.refresh_current(cx)),
                    ))
                    .child(
                        small_button("top-lock", t("锁定钱包"), true).on_click(cx.listener(
                            |this, _: &ClickEvent, window, cx| this.lock_wallet(window, cx),
                        )),
                    ),
            )
    }

    pub(crate) fn render_main(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let content: AnyElement = match self.tab {
            Tab::Btc => self.render_btc(window, cx),
            Tab::Evm => self.render_evm(window, cx),
            Tab::Solana => self.render_solana(window, cx),
            Tab::History => self.render_history(window, cx),
            Tab::Settings => self.render_settings(window, cx),
        };

        let mut root = div()
            .flex()
            .flex_col()
            .size_full()
            .child(self.render_top_bar(window, cx))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_hidden()
                    .child(self.render_sidebar(cx))
                    .child(
                        div()
                            .id("main-content")
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .h_full()
                            .overflow_y_scrollbar()
                            .p_6()
                            .child(content),
                    ),
            );

        if self.send.is_some() {
            root = root.child(self.render_send_overlay(window, cx));
        }
        if self.add_token.is_some() {
            root = root.child(self.render_add_token_overlay(window, cx));
        }
        if self.add_sol_token.is_some() {
            root = root.child(self.render_add_sol_token_overlay(window, cx));
        }
        root.into_any_element()
    }
}
