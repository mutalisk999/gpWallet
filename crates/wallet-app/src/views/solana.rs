//! Solana panel: cluster switch, shared address card, asset list and SPL token dialog.

use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use wallet_core::i18n::{t, tf};
use wallet_core::service::solana::{SolAssetBalanceDto, SolAssetKind};
use wallet_core::solana::SolNetwork;
use wallet_core::WalletError;

use crate::app::{AddTokenState, WalletApp};
use crate::theme;
use crate::widgets;
use crate::widgets::*;

impl WalletApp {
    pub(crate) fn open_add_sol_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add_sol_token_seq += 1;
        self.add_sol_token = Some(AddTokenState {
            busy: false,
            error: None,
        });
        self.clear_input(&self.sol_token_mint_input, window, cx);
        self.clear_input(&self.sol_token_symbol_input, window, cx);
        cx.notify();
    }

    pub(crate) fn close_add_sol_token(&mut self, cx: &mut Context<Self>) {
        if let Some(state) = &self.add_sol_token {
            if state.busy {
                return;
            }
        }
        self.add_sol_token_seq += 1;
        self.add_sol_token = None;
        cx.notify();
    }

    pub(crate) fn submit_add_sol_token(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.add_sol_token.as_ref() else {
            return;
        };
        if state.busy {
            return;
        }
        let mint = self
            .read_input(&self.sol_token_mint_input, cx)
            .trim()
            .to_string();
        let symbol = self
            .read_input(&self.sol_token_symbol_input, cx)
            .trim()
            .to_string();
        if mint.is_empty() {
            if let Some(s) = self.add_sol_token.as_mut() {
                s.error = Some(t("请输入代币铸造地址").into());
            }
            cx.notify();
            return;
        }
        self.add_sol_token_seq += 1;
        let seq = self.add_sol_token_seq;
        if let Some(s) = self.add_sol_token.as_mut() {
            s.busy = true;
            s.error = None;
        }
        cx.notify();

        let network = self.sol_network;
        let symbol_override = if symbol.is_empty() {
            None
        } else {
            Some(symbol)
        };
        let task = self
            .service
            .sol_add_custom_token(network, mint, symbol_override);
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err(WalletError::other(t("后台任务已取消"))));
            let _ = this.update(cx, |this, cx| {
                if this.add_sol_token_seq != seq {
                    return;
                }
                match result {
                    Ok(info) => {
                        this.add_sol_token = None;
                        this.notify_toast(
                            tf(
                                "已添加代币 {}（{}）",
                                &[info.symbol.as_str(), info.mint.as_str()],
                            ),
                            false,
                            cx,
                        );
                        if this.sol_network == network {
                            this.refresh_sol(cx);
                        }
                    }
                    Err(e) => {
                        if let Some(s) = this.add_sol_token.as_mut() {
                            s.busy = false;
                            s.error = Some(e.to_string());
                        }
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn remove_custom_sol_token(
        &mut self,
        network: SolNetwork,
        mint: String,
        cx: &mut Context<Self>,
    ) {
        if self.service.sol_remove_custom_token(network, &mint) {
            self.notify_toast(t("已移除自定义 SPL 代币"), false, cx);
            if self.sol_network == network {
                self.refresh_sol(cx);
            }
        }
        cx.notify();
    }

    // ---- Solana RPC settings (rendered on the Settings page) ----

    pub(crate) fn sol_settings_set_custom_rpc(&mut self, cx: &mut Context<Self>) {
        if self.sol_rpc_busy {
            return;
        }
        let url = self.read_input(&self.sol_rpc_input, cx).trim().to_string();
        if url.is_empty() {
            self.sol_rpc_err = Some(t("请输入 RPC 地址（以 https:// 开头）").into());
            cx.notify();
            return;
        }
        let network = self.settings_sol_network;
        self.sol_rpc_busy = true;
        self.sol_rpc_err = None;
        self.sol_rpc_seq += 1;
        let seq = self.sol_rpc_seq;
        cx.notify();
        let task = self.service.sol_set_custom_rpc(network, url);
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err(WalletError::other(t("后台任务已取消"))));
            let _ = this.update(cx, |this, cx| {
                if this.sol_rpc_seq != seq {
                    return;
                }
                this.sol_rpc_busy = false;
                match result {
                    Ok(()) => {
                        this.sol_probes = None;
                        this.sol_rpc_err = None;
                        this.sol_rpc_info =
                            Some(this.service.sol_rpc_info(this.settings_sol_network));
                        this.notify_toast(t("自定义 RPC 已验证并启用"), false, cx);
                        if this.sol_network == network {
                            this.refresh_sol(cx);
                        }
                    }
                    Err(e) => {
                        this.sol_rpc_err = Some(e.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn sol_settings_reprobe(&mut self, cx: &mut Context<Self>) {
        if self.sol_rpc_busy {
            return;
        }
        let network = self.settings_sol_network;
        self.sol_rpc_busy = true;
        self.sol_probes = None;
        self.sol_rpc_err = None;
        self.sol_rpc_seq += 1;
        let seq = self.sol_rpc_seq;
        cx.notify();
        let task = self.service.sol_reprobe(network);
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err(WalletError::other(t("后台任务已取消"))));
            let _ = this.update(cx, |this, cx| {
                if this.sol_rpc_seq != seq {
                    return;
                }
                this.sol_rpc_busy = false;
                match result {
                    Ok(ranked) => {
                        let best = ranked.first().map(|p| p.url.clone()).unwrap_or_default();
                        this.sol_probes = Some(ranked);
                        this.sol_rpc_err = None;
                        this.sol_rpc_info =
                            Some(this.service.sol_rpc_info(this.settings_sol_network));
                        this.notify_toast(
                            tf("测速完成，已选择最优节点：{}", &[&short_addr(&best)]),
                            false,
                            cx,
                        );
                        if this.sol_network == network {
                            this.refresh_sol(cx);
                        }
                    }
                    Err(e) => {
                        this.sol_rpc_err = Some(e.to_string());
                        this.sol_rpc_info =
                            Some(this.service.sol_rpc_info(this.settings_sol_network));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn sol_settings_clear_custom(&mut self, cx: &mut Context<Self>) {
        if self.sol_rpc_busy {
            return;
        }
        let network = self.settings_sol_network;
        self.service.sol_clear_custom_rpc(network);
        self.sol_probes = None;
        self.sol_rpc_err = None;
        self.sol_rpc_info = Some(self.service.sol_rpc_info(network));
        self.notify_toast(t("已恢复自动选择 RPC 节点"), false, cx);
        if self.sol_network == network {
            self.refresh_sol(cx);
        }
    }

    fn sol_asset_row(
        &self,
        idx: usize,
        asset: &SolAssetBalanceDto,
        network: SolNetwork,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let kind_badge: AnyElement = match &asset.asset {
            SolAssetKind::Native => {
                badge(t("原生币"), theme::SOL_SOFT, theme::SOL_TEXT).into_any_element()
            }
            SolAssetKind::Spl { .. } => {
                if asset.builtin {
                    badge(t("内置"), theme::ACCENT_SOFT, theme::ACCENT_TEXT).into_any_element()
                } else {
                    badge(t("自定义"), theme::WARN_SOFT, theme::WARN_TEXT).into_any_element()
                }
            }
        };
        let contract_line = match &asset.asset {
            SolAssetKind::Native => tf("{} 原生资产", &[t(network.short_label())]),
            SolAssetKind::Spl { mint } => tf("铸造 {}", &[short_addr(mint).as_str()]),
        };
        let send_asset = asset.asset.clone();
        let send_symbol = asset.symbol.clone();

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap_3()
            .p_4()
            .bg(rgb(theme::SURFACE))
            .border_1()
            .border_color(rgb(theme::BORDER))
            .rounded(px(10.))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .w(px(38.))
                            .h(px(38.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(rgb(theme::CARD_HOVER))
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .child(asset.symbol.chars().take(3).collect::<String>()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_base()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme::TEXT))
                                            .child(asset.symbol.clone()),
                                    )
                                    .child(kind_badge),
                            )
                            .child(faint(contract_line))
                            .when_some(asset.error.as_deref(), |d, err| {
                                d.child(
                                    faint(tf("读取失败：{}", &[err])).text_color(rgb(theme::WARN)),
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap_1()
                            .when(asset.error.is_some(), |d| {
                                d.child(faint(t("读取失败")).text_color(rgb(theme::WARN)))
                            })
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme::TEXT))
                                    .child(format!("{} {}", asset.balance, asset.symbol)),
                            ),
                    )
                    .child(
                        small_button(
                            SharedString::from(format!("sol-send-{idx}")),
                            t("发送"),
                            asset.error.is_none(),
                        )
                        .when(asset.error.is_none(), |d| {
                            d.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.open_sol_send(
                                    window,
                                    cx,
                                    send_asset.clone(),
                                    send_symbol.clone(),
                                )
                            }))
                        }),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_solana(&self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let network = self.sol_network;

        let header = page_header(
            "Solana",
            div().flex().flex_row().flex_wrap().gap_2().children(
                SolNetwork::ALL.into_iter().enumerate().map(|(i, n)| {
                    chip(
                        SharedString::from(format!("sol-network-{i}")),
                        t(n.short_label()),
                        network == n,
                        if n.is_testnet() {
                            theme::GREEN
                        } else {
                            theme::SOL
                        },
                    )
                    .on_click(
                        cx.listener(move |this, _: &ClickEvent, _, cx| this.set_sol_network(n, cx)),
                    )
                }),
            ),
        );

        let mut root = div().flex().flex_col().gap_4().child(header);

        if network.is_testnet() {
            let faucets = network.faucet_urls();
            let links = div()
                .flex()
                .flex_row()
                .items_center()
                .flex_wrap()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::WARN_TEXT))
                        .child(t("测试网水龙头：")),
                )
                .children(faucets.iter().enumerate().map(|(i, url)| {
                    let url = (*url).to_string();
                    small_button(
                        SharedString::from(format!("sol-faucet-{i}")),
                        tf("水龙头 {} ↗", &[(i + 1).to_string().as_str()]),
                        true,
                    )
                    .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                        widgets::open_url(cx, &url);
                    }))
                }));
            root = root.child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(px(8.))
                    .bg(rgb(theme::WARN_SOFT))
                    .border_1()
                    .border_color(rgb(theme::WARN_BORDER))
                    .child(links),
            );
        }

        // ---- Address card ----
        let address = self
            .sol_assets
            .as_ref()
            .filter(|a| a.network == network)
            .map(|a| a.address.as_str())
            .or(self.sol_address.as_deref());

        if let Some(addr) = address {
            let addr_copy = addr.to_string();
            let explorer = network.explorer_address_url(addr);
            let qr = qr_view(addr, 132.);
            root = root.child(
                card()
                    .flex()
                    .flex_row()
                    .gap_5()
                    .items_center()
                    .child(qr)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .flex_1()
                            .min_w(px(0.))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .child(card_title(t("Solana 收款地址")))
                                    .child(badge(
                                        tf(
                                            if network.is_testnet() {
                                                "{} · 测试网"
                                            } else {
                                                "{} · 主网"
                                            },
                                            &[t(network.short_label())],
                                        ),
                                        if network.is_testnet() {
                                            theme::GREEN_SOFT
                                        } else {
                                            theme::SOL_SOFT
                                        },
                                        if network.is_testnet() {
                                            theme::GREEN_TEXT
                                        } else {
                                            theme::SOL_TEXT
                                        },
                                    )),
                            )
                            .child(mono(addr).text_size(px(15.)))
                            .child(muted(t(
                                "同一助记词在 Solana 主网与 Devnet 上共用此地址（m/44'/501'/0'/0'，与 Phantom / Solflare 默认路径一致）。",
                            )))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap_2()
                                    .child(
                                        small_button("sol-copy-addr", t("复制地址"), true).on_click(
                                            cx.listener(move |this, _: &ClickEvent, _, cx| {
                                                let text = addr_copy.clone();
                                                this.copy(&text, t("收款地址"), cx);
                                            }),
                                        ),
                                    )
                                    .child(
                                        small_button("sol-open-addr", t("在浏览器中查看 ↗"), true)
                                            .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                                                widgets::open_url(cx, &explorer);
                                            })),
                                    ),
                            ),
                    ),
            );
        }

        // ---- Assets card ----
        let loading = self.sol_loading;
        let mut assets_card = card().child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(card_title(t("资产")))
                        .when(loading, |d| d.child(faint(t("刷新中…")))),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(
                            small_button("sol-refresh", t("刷新余额"), !loading).on_click(
                                cx.listener(|this, _: &ClickEvent, _, cx| this.refresh_sol(cx)),
                            ),
                        )
                        .child(small_button("sol-add-token", t("添加代币"), true).on_click(
                            cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.open_add_sol_token(window, cx)
                            }),
                        )),
                ),
        );

        if let Some(err) = &self.sol_err {
            assets_card = assets_card.child(error_box(tf("加载失败：{}", &[err.as_str()])));
        }

        match self.sol_assets.as_ref().filter(|a| a.network == network) {
            Some(dto) => {
                let rows: Vec<AnyElement> = dto
                    .assets
                    .iter()
                    .enumerate()
                    .map(|(i, a)| self.sol_asset_row(i, a, network, cx))
                    .collect();
                assets_card = assets_card
                    .child(div().flex().flex_col().gap_2().children(rows))
                    .child(faint(tf("当前 RPC：{}", &[dto.rpc_url.as_str()])))
                    .child(faint(t(
                        "Solana RPC 节点已通过 genesis hash 校验；可在「设置」中重新测速或填写自定义 RPC。",
                    )));
            }
            None => {
                if loading {
                    assets_card = assets_card.child(muted(t("正在连接 Solana RPC 并读取余额…")));
                } else if self.sol_err.is_none() {
                    assets_card = assets_card.child(muted(t("点击「刷新余额」加载 Solana 资产。")));
                }
            }
        }
        root.child(assets_card).into_any_element()
    }

    pub(crate) fn render_add_sol_token_overlay(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(state) = self.add_sol_token.as_ref() else {
            return div().into_any_element();
        };
        let network = self.sol_network;
        let busy = state.busy;

        let card = card()
            .w(px(540.))
            .shadow_lg()
            .id("add-sol-token-card")
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(page_title(t("添加自定义 SPL 代币")))
                    .child(badge(t(network.short_label()), theme::SOL_SOFT, theme::SOL_TEXT)),
            )
            .child(muted(tf(
                "代币将保存在本机并仅显示在 {} 网络中。",
                &[t(network.label())],
            )))
            .child(field_label(t("代币铸造地址")))
            .child(Input::new(&self.sol_token_mint_input).w_full())
            .child(field_label(t("代币符号（可选）")))
            .child(Input::new(&self.sol_token_symbol_input).w_full())
            .child(faint(t(
                "将读取铸造账户的 decimals 与 Metaplex 元数据中的符号；若元数据缺失，请手动填写符号后重试。",
            )))
            .when_some(state.error.as_deref(), |d, e| d.child(error_box(e)))
            .child(
                action_row()
                    .child(
                        secondary_button("sol-token-cancel", t("取消"), !busy).on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| this.close_add_sol_token(cx)),
                        ),
                    )
                    .child(
                        primary_button(
                            "sol-token-submit",
                            if busy {
                                t("读取铸造账户中…")
                            } else {
                                t("读取并添加")
                            },
                            !busy,
                        )
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.submit_add_sol_token(window, cx)
                        })),
                    ),
            );

        overlay_backdrop("add-sol-token-backdrop", card)
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.close_add_sol_token(cx)))
            .into_any_element()
    }
}
