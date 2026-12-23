//! Local send history page.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use wallet_core::history::{
    btc_network_from_key, evm_chain_from_key, sol_network_from_key, ChainKind, SendRecord, TxStatus,
    CONFIRMATION_TARGET,
};
use wallet_core::i18n::{t, tf};

use crate::app::{Tab, WalletApp};
use crate::theme;
use crate::widgets;
use crate::widgets::*;

fn record_network_label(rec: &SendRecord) -> String {
    match rec.chain_kind {
        ChainKind::Btc => btc_network_from_key(&rec.network)
            .map(|n| {
                if n.is_testnet() {
                    t("Bitcoin Testnet4 · 测试网").to_string()
                } else {
                    t("Bitcoin Mainnet · 主网").to_string()
                }
            })
            .unwrap_or_else(|| rec.network.clone()),
        ChainKind::Evm => evm_chain_from_key(&rec.network)
            .map(|c| {
                tf(
                    if c.is_testnet() {
                        "{} · 测试网"
                    } else {
                        "{} · 主网"
                    },
                    &[t(c.short_label())],
                )
            })
            .unwrap_or_else(|| rec.network.clone()),
        ChainKind::Solana => sol_network_from_key(&rec.network)
            .map(|n| {
                tf(
                    if n.is_testnet() {
                        "{} · 测试网"
                    } else {
                        "{} · 主网"
                    },
                    &[t(n.short_label())],
                )
            })
            .unwrap_or_else(|| rec.network.clone()),
    }
}

fn record_native(rec: &SendRecord) -> (String, u8, bool) {
    // (symbol, decimals, is_testnet)
    match rec.chain_kind {
        ChainKind::Btc => {
            let net = btc_network_from_key(&rec.network);
            (
                "BTC".to_string(),
                8,
                net.map(|n| n.is_testnet()).unwrap_or(false),
            )
        }
        ChainKind::Evm => {
            let chain = evm_chain_from_key(&rec.network);
            (
                chain
                    .map(|c| c.native_symbol().to_string())
                    .unwrap_or_else(|| "ETH".into()),
                chain.map(|c| c.native_decimals()).unwrap_or(18),
                chain.map(|c| c.is_testnet()).unwrap_or(false),
            )
        }
        ChainKind::Solana => {
            let net = sol_network_from_key(&rec.network);
            (
                "SOL".to_string(),
                9,
                net.map(|n| n.is_testnet()).unwrap_or(false),
            )
        }
    }
}

impl WalletApp {
    pub(crate) fn render_history(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let header = page_header(
            t("发送记录"),
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    chip(
                        "hist-all",
                        t("全部"),
                        self.history_filter.is_none(),
                        theme::ACCENT,
                    )
                    .on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.set_history_filter(None, cx)
                        }),
                    ),
                )
                .child(
                    chip(
                        "hist-btc",
                        "BTC",
                        self.history_filter == Some(ChainKind::Btc),
                        theme::BTC,
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.set_history_filter(Some(ChainKind::Btc), cx)
                    })),
                )
                .child(
                    chip(
                        "hist-evm",
                        "EVM",
                        self.history_filter == Some(ChainKind::Evm),
                        theme::EVM,
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.set_history_filter(Some(ChainKind::Evm), cx)
                    })),
                )
                .child(
                    chip(
                        "hist-sol",
                        "Solana",
                        self.history_filter == Some(ChainKind::Solana),
                        theme::SOL,
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.set_history_filter(Some(ChainKind::Solana), cx)
                    })),
                )
                .child(
                    small_button(
                        "hist-refresh",
                        if self.history_loading {
                            t("刷新中…")
                        } else {
                            t("刷新状态")
                        },
                        !self.history_loading,
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.refresh_history(cx))),
                ),
        );

        let records: Vec<&SendRecord> = self
            .history
            .iter()
            .filter(|r| match self.history_filter {
                None => true,
                Some(k) => r.chain_kind == k,
            })
            .collect();

        let mut root = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(header)
            .child(faint(t(
                "仅记录本机发起的发送交易，数据保存在本地。待确认交易会定时查询链上状态；如长时间未确认，请检查网络手续费是否过低。",
            )));

        if records.is_empty() {
            root = root.child(
                card()
                    .child(card_title(t("暂无发送记录")))
                    .child(muted(t("完成第一笔 BTC、EVM 或 Solana 转账后，交易会显示在这里。")))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(
                                small_button("hist-empty-btc", t("前往 Bitcoin 面板"), true)
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.select_tab(Tab::Btc, cx)
                                    })),
                            )
                            .child(
                                small_button("hist-empty-evm", t("前往 EVM 面板"), true).on_click(
                                    cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.select_tab(Tab::Evm, cx)
                                    }),
                                ),
                            )
                            .child(
                                small_button("hist-empty-sol", t("前往 Solana 面板"), true).on_click(
                                    cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.select_tab(Tab::Solana, cx)
                                    }),
                                ),
                            ),
                    ),
            );
            return root.into_any_element();
        }

        let cards: Vec<AnyElement> = records
            .into_iter()
            .enumerate()
            .map(|(idx, rec)| {
                let net_label = record_network_label(rec);
                let (native_symbol, native_decimals, is_testnet) = record_native(rec);
                let status_badge: AnyElement = match rec.status {
                    TxStatus::Pending => {
                        badge(t("待确认"), theme::WARN_SOFT, theme::WARN_TEXT).into_any_element()
                    }
                    TxStatus::Confirmed => badge(
                        if rec.confirmations >= CONFIRMATION_TARGET {
                            tf(
                                "已确认 · {}+ 确认",
                                &[CONFIRMATION_TARGET.to_string().as_str()],
                            )
                        } else if rec.confirmations > 0 {
                            tf(
                                "已确认 · {} 确认",
                                &[rec.confirmations.to_string().as_str()],
                            )
                        } else {
                            t("已确认").to_string()
                        },
                        theme::GREEN_SOFT,
                        theme::GREEN_TEXT,
                    )
                    .into_any_element(),
                    TxStatus::Failed => {
                        badge(t("失败"), theme::DANGER_SOFT, theme::DANGER_TEXT).into_any_element()
                    }
                };
                let amount_text = format!("{} {}", fmt_units(&rec.amount, rec.decimals), rec.asset);
                let fee_text =
                    format!("{} {}", fmt_units(&rec.fee, native_decimals), native_symbol);
                let txid = rec.txid.clone();
                let txid_copy = txid.clone();
                let explorer = rec.explorer_url();
                let to = rec.to.clone();
                let error = rec.error.clone();
                let created = format_time(rec.created_at);
                let net_badge: AnyElement = if is_testnet {
                    badge(net_label, theme::GREEN_SOFT, theme::GREEN_TEXT).into_any_element()
                } else {
                    match rec.chain_kind {
                        ChainKind::Btc => {
                            badge(net_label, theme::BTC_SOFT, theme::BTC).into_any_element()
                        }
                        ChainKind::Evm => {
                            badge(net_label, theme::EVM_SOFT, theme::EVM_TEXT).into_any_element()
                        }
                        ChainKind::Solana => {
                            badge(net_label, theme::SOL_SOFT, theme::SOL_TEXT).into_any_element()
                        }
                    }
                };

                let mut card_div = surface_box()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(net_badge)
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme::TEXT))
                                            .child(amount_text),
                                    ),
                            )
                            .child(status_badge),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_2()
                            .child(faint(t("收款地址")))
                            .child(mono_dim(to)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .flex_wrap()
                            .gap_2()
                            .child(mono_dim(short_txid(&txid)))
                            .child(
                                small_button(
                                    SharedString::from(format!("hist-copy-{idx}")),
                                    t("复制 Txid"),
                                    true,
                                )
                                .on_click(cx.listener(
                                    move |this, _: &ClickEvent, _, cx| {
                                        let text = txid_copy.clone();
                                        this.copy(&text, t("交易 ID"), cx);
                                    },
                                )),
                            )
                            .when_some(explorer, |d, url| {
                                d.child(
                                    small_button(
                                        SharedString::from(format!("hist-open-{idx}")),
                                        t("区块浏览器 ↗"),
                                        true,
                                    )
                                    .on_click(cx.listener(
                                        move |_, _: &ClickEvent, _, cx| {
                                            widgets::open_url(cx, &url);
                                        },
                                    )),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap_4()
                            .child(faint(tf(
                                "手续费（{}）：{}",
                                &[
                                    t(if rec.status == TxStatus::Pending {
                                        "上限/预估"
                                    } else {
                                        "实际"
                                    }),
                                    fee_text.as_str(),
                                ],
                            )))
                            .child(faint(tf("时间：{}", &[created.as_str()])))
                            .when_some(rec.nonce, |d, n| {
                                d.child(faint(tf("Nonce：{}", &[n.to_string().as_str()])))
                            }),
                    );

                if let Some(err) = error {
                    card_div = card_div.child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::DANGER_TEXT))
                            // Stored errors are static keys; translate at render so
                            // records persisted under the other language follow the switch.
                            .child(tf("错误：{}", &[t(err.as_str())])),
                    );
                }
                card_div.into_any_element()
            })
            .collect();
        root.child(div().flex().flex_col().gap_3().children(cards))
            .into_any_element()
    }
}
