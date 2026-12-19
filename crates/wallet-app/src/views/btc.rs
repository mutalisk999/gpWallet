//! Bitcoin panel: network switch, four address types, balances, receive & send entry.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use wallet_core::btc::BtcNetwork;
use wallet_core::hd::BtcAddressType;

use crate::app::WalletApp;
use crate::theme;
use crate::widgets;
use crate::widgets::*;

impl WalletApp {
    pub(crate) fn set_btc_kind(&mut self, kind: BtcAddressType, cx: &mut Context<Self>) {
        self.btc_kind = kind;
        cx.notify();
    }

    pub(crate) fn render_btc(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let net = self.btc_network;

        let network_row = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(page_title("Bitcoin 钱包"))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .child(
                        chip(
                            "btc-net-main",
                            "主网 Mainnet",
                            net == BtcNetwork::Mainnet,
                            theme::BTC,
                        )
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _, cx| {
                                this.set_btc_network(BtcNetwork::Mainnet, cx)
                            },
                        )),
                    )
                    .child(
                        chip(
                            "btc-net-test4",
                            "测试网 Testnet4",
                            net == BtcNetwork::Testnet4,
                            theme::GREEN,
                        )
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _, cx| {
                                this.set_btc_network(BtcNetwork::Testnet4, cx)
                            },
                        )),
                    ),
            );

        let kinds_row = div().flex().flex_row().flex_wrap().gap_2().children(
            BtcAddressType::ALL
                .into_iter()
                .enumerate()
                .map(|(i, kind)| {
                    chip(
                        SharedString::from(format!("btc-kind-{i}")),
                        kind.label(),
                        self.btc_kind == kind,
                        theme::ACCENT,
                    )
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.set_btc_kind(kind, cx)),
                    )
                }),
        );

        let account = self
            .btc_accounts
            .iter()
            .find(|a| a.kind == self.btc_kind)
            .cloned();
        let balance = self
            .btc_balances
            .as_ref()
            .and_then(|list| list.iter().find(|b| b.kind == self.btc_kind))
            .cloned();

        let mut body = div().flex().flex_row().gap_4().items_start();

        // ---- Receive / address card ----
        if let Some(acc) = account {
            let addr = acc.address.clone();
            let addr_copy = addr.clone();
            let change = acc.change_address.clone();
            let change_copy = change.clone();
            let explorer = net.explorer_address_url(&addr);
            let kind_label = acc.label.clone();

            let mut left = card()
                .flex_1()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(section_title("收款地址"))
                        .child(badge(kind_label, theme::BTC_SOFT, theme::BTC)))
                .child(
                    div()
                        .font_family(theme::MONO_FONT)
                        .text_color(rgb(theme::TEXT))
                        .child(addr.clone()),
                )
                .child(
                    div().flex().flex_row().items_center().gap_4()
                        .child(qr_view(&addr, 176.))
                        .child(
                            div().flex().flex_col().gap_2().flex_1()
                                .child(muted("扫描二维码或复制地址收款。该地址由您的助记词确定性派生，可长期重复使用。"))
                                .child(div().flex().flex_row().gap_2()
                                    .child(small_button("btc-copy-addr", "复制收款地址", true).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        let text = addr_copy.clone();
                                        this.copy(&text, "收款地址", cx);
                                    })))
                                    .child(small_button("btc-open-addr", "在浏览器中查看 ↗", true).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        widgets::open_url(cx, &explorer);
                                        let _ = this;
                                    })))
                                )
                                .child(
                                    div().flex().flex_col().gap_1().mt_1()
                                        .child(faint("找零地址（/1/0）"))
                                        .child(div().font_family(theme::MONO_FONT).text_xs().text_color(rgb(theme::TEXT_DIM)).child(change.clone()))
                                        .child(small_button("btc-copy-change", "复制找零地址", true).on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                            let text = change_copy.clone();
                                            this.copy(&text, "找零地址", cx);
                                        })))
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(faint(format!(
                            "派生路径 m/{}/{}'/0'/0/0 · 找零 m/{}/{}'/1'/0",
                            acc.kind.purpose(),
                            net.coin_type(),
                            acc.kind.purpose(),
                            net.coin_type()
                        )))
                        .when(net.is_testnet(), |d| {
                            d.child(small_button("btc-faucet", "Testnet4 水龙头 ↗", true).on_click(
                                cx.listener(|_, _: &ClickEvent, _, cx| {
                                    widgets::open_url(cx, "https://mempool.space/testnet4/faucet");
                                }),
                            ))
                        }),
                );
            if net.is_testnet() {
                left = left.child(info_box(
                    "当前为测试网 Testnet4，仅用于测试。测试币没有实际价值，可从水龙头领取。",
                ));
            }
            body = body.child(left);
        } else {
            body = body.child(card().flex_1().child(muted("正在派生地址…")));
        }

        // ---- Balance card ----
        let mut right = card()
            .flex_1()
            .child(section_title("余额（已确认 + 待确认）"));
        if self.btc_loading && self.btc_balances.is_none() {
            right = right.child(muted("正在从 mempool.space 加载 UTXO…"));
        }
        if let Some(err) = &self.btc_balances_err {
            right = right.child(error_box(format!("余额加载失败：{err}")));
        }
        if let Some(bal) = &balance {
            let confirmed = fmt_units(&bal.confirmed_sat.to_string(), 8);
            let pending = fmt_units(&bal.pending_sat.to_string(), 8);
            right = right
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(faint("已确认余额"))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_end()
                                .gap_2()
                                .child(
                                    div()
                                        .text_3xl()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(rgb(theme::TEXT))
                                        .child(confirmed),
                                )
                                .child(
                                    div()
                                        .text_lg()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme::TEXT_DIM))
                                        .child("BTC"),
                                ),
                        )
                        .child(faint(format!("≈ {} satoshi", bal.confirmed_sat))),
                )
                .child(
                    surface_box()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_between()
                                .child(muted("待确认"))
                                .child(
                                    div()
                                        .text_color(rgb(if bal.pending_sat > 0 {
                                            theme::WARN
                                        } else {
                                            theme::TEXT_DIM
                                        }))
                                        .child(format!("{pending} BTC")),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_between()
                                .child(muted("已确认 UTXO"))
                                .child(
                                    div()
                                        .text_color(rgb(theme::TEXT))
                                        .child(format!("{} 个", bal.utxo_count)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .justify_between()
                                .child(muted("未确认 UTXO"))
                                .child(
                                    div()
                                        .text_color(rgb(theme::TEXT))
                                        .child(format!("{} 个", bal.pending_count)),
                                ),
                        ),
                )
                .child(faint(
                    "仅已确认的 UTXO 可用于付款；待确认余额需等待区块确认。",
                ));
        } else if !self.btc_loading {
            right = right.child(muted("暂无余额数据，请点击刷新。"));
        }

        right = right
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .child(
                        primary_button("btc-send-btn", "付款", self.btc_balances.is_some())
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.open_btc_send(window, cx)
                            })),
                    )
                    .child(
                        secondary_button(
                            "btc-refresh-btn",
                            if self.btc_loading { "刷新中…" } else { "刷新余额" },
                            !self.btc_loading,
                        )
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.refresh_btc(cx)
                        })),
                    ),
            )
            .child(faint(
                "付款仅花费当前地址类型的已确认 UTXO，找零返回同一类型的找零地址。费率与广播均通过 mempool.space。",
            ));
        if let Some(err) = &self.btc_fees_err {
            right = right.child(faint(format!("推荐费率获取失败：{err}")));
        }

        body = body.child(right);

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(network_row)
            .child(kinds_row)
            .child(body)
            .into_any_element()
    }
}
