//! Main application shell: top bar, sidebar navigation, content dispatch and overlays.

use gpui_kit::*;
use wallet_core::btc::BtcNetwork;
use wallet_core::evm::EvmChain;
use wallet_core::history::ChainKind;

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
            Tab::History => {
                self.history = self.service.history();
                self.refresh_history(cx);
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
        dot: u32,
        tab: Tab,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let active = self.tab == tab;
        div()
            .id(id)
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .h(px(38.))
            .px(px(12.))
            .rounded(px(8.))
            .bg(rgb(if active {
                theme::ACCENT_SOFT
            } else {
                theme::SURFACE
            }))
            .text_color(rgb(if active { theme::TEXT } else { theme::TEXT_DIM }))
            .font_weight(if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            })
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::CARD_HOVER)))
            .child(div().w(px(8.)).h(px(8.)).rounded_full().bg(rgb(dot)))
            .child(label)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| this.select_tab(tab, cx)))
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .justify_between()
            .w(px(200.))
            .flex_none()
            .h_full()
            .p_4()
            .gap_2()
            .bg(rgb(theme::SURFACE))
            .border_r_1()
            .border_color(rgb(theme::BORDER))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .px(px(8.))
                            .pb(px(6.))
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme::TEXT_FAINT))
                            .child("钱包"),
                    )
                    .child(self.nav_item("nav-btc", "Bitcoin", theme::BTC, Tab::Btc, cx))
                    .child(self.nav_item("nav-evm", "EVM 网络", theme::EVM, Tab::Evm, cx))
                    .child(self.nav_item("nav-history", "发送记录", 0x58a6ff, Tab::History, cx))
                    .child(self.nav_item("nav-settings", "设置", 0x8b949e, Tab::Settings, cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px(px(8.))
                    .child(faint("GPWallet v0.1.0"))
                    .child(faint("本地加密存储 · 密钥不上传")),
            )
    }

    fn render_top_bar(&self, _window: &mut Window, cx: &mut Context<Self>) -> Div {
        let badge: AnyElement = match self.tab {
            Tab::Btc => {
                let net = self.btc_network;
                if net.is_testnet() {
                    badge("Bitcoin Testnet4 · 测试网", theme::GREEN_SOFT, 0x7ee2a8)
                        .into_any_element()
                } else {
                    badge("Bitcoin Mainnet · 主网", theme::BTC_SOFT, theme::BTC).into_any_element()
                }
            }
            Tab::Evm => {
                let chain = self.evm_chain;
                let label = format!(
                    "{} · {}",
                    chain.short_label(),
                    if chain.is_testnet() {
                        "测试网"
                    } else {
                        "主网"
                    }
                );
                if chain.is_testnet() {
                    badge(label, theme::GREEN_SOFT, 0x7ee2a8).into_any_element()
                } else {
                    badge(label, theme::EVM_SOFT, 0xc5bcff).into_any_element()
                }
            }
            Tab::History => badge("本地发送记录", theme::ACCENT_SOFT, 0xbcd4ff).into_any_element(),
            Tab::Settings => badge("设置", theme::CARD_HOVER, theme::TEXT_DIM).into_any_element(),
        };

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .h(px(56.))
            .flex_none()
            .px(px(20.))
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
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child("GPWallet"),
                    )
                    .child(badge),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(small_button("top-refresh", "刷新", true).on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| this.refresh_current(cx)),
                    ))
                    .child(
                        small_button("top-lock", "锁定钱包", true).on_click(cx.listener(
                            |this, _: &ClickEvent, window, cx| this.lock_wallet(window, cx),
                        )),
                    ),
            )
    }

    pub(crate) fn render_main(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let content: AnyElement = match self.tab {
            Tab::Btc => self.render_btc(window, cx),
            Tab::Evm => self.render_evm(window, cx),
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
                            .overflow_y_scroll()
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
        root.into_any_element()
    }
}
