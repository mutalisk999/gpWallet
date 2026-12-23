//! Settings page: per-chain RPC selection/probing/custom override and custom token management.

use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use wallet_core::evm::chainlist::ProbedRpc;
use wallet_core::evm::EvmChain;
use wallet_core::i18n::{self, t, tf, Lang};
use wallet_core::solana::SolNetwork;
use wallet_core::WalletError;

use crate::app::WalletApp;
use crate::theme;
use crate::widgets::*;

impl WalletApp {
    pub(crate) fn set_settings_chain(
        &mut self,
        chain: EvmChain,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.rpc_busy {
            return;
        }
        self.settings_chain = chain;
        self.rpc_info = Some(self.service.evm_rpc_info(chain));
        self.rpc_probes = None;
        self.rpc_err = None;
        self.rpc_seq += 1;
        self.clear_input(&self.custom_rpc_input, window, cx);
        cx.notify();
    }

    pub(crate) fn set_settings_sol_network(&mut self, network: SolNetwork, cx: &mut Context<Self>) {
        if self.sol_rpc_busy {
            // Silently ignoring the click looks like a broken chip; say why.
            self.notify_toast(t("正在测速或验证 RPC，请稍候"), false, cx);
            return;
        }
        // The Settings page keeps its own network selection (mirroring the EVM
        // chain selector) so inspecting another cluster does not switch the
        // Solana panel, its send context or trigger a balance refresh.
        self.settings_sol_network = network;
        // Re-read even when the chip is already selected so a stale card recovers.
        self.sol_rpc_info = Some(self.service.sol_rpc_info(network));
        self.sol_probes = None;
        self.sol_rpc_err = None;
        self.sol_rpc_seq += 1;
        cx.notify();
    }

    pub(crate) fn reload_rpc_info(&mut self, cx: &mut Context<Self>) {
        self.rpc_info = Some(self.service.evm_rpc_info(self.settings_chain));
        cx.notify();
    }

    pub(crate) fn settings_reprobe(&mut self, cx: &mut Context<Self>) {
        if self.rpc_busy {
            return;
        }
        let chain = self.settings_chain;
        self.rpc_busy = true;
        self.rpc_probes = None;
        self.rpc_err = None;
        self.rpc_seq += 1;
        let seq = self.rpc_seq;
        cx.notify();
        let task = self.service.evm_reprobe(chain);
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err(WalletError::other(t("后台任务已取消"))));
            let _ = this.update(cx, |this, cx| {
                if this.rpc_seq != seq {
                    return;
                }
                this.rpc_busy = false;
                match result {
                    Ok(ranked) => {
                        let best = ranked.first().map(|p| p.url.clone()).unwrap_or_default();
                        this.rpc_probes = Some(ranked);
                        this.rpc_err = None;
                        this.rpc_info = Some(this.service.evm_rpc_info(this.settings_chain));
                        this.notify_toast(
                            tf("测速完成，已选择最优节点：{}", &[&short_addr(&best)]),
                            false,
                            cx,
                        );
                    }
                    Err(e) => {
                        this.rpc_err = Some(e.to_string());
                        this.rpc_info = Some(this.service.evm_rpc_info(this.settings_chain));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn settings_set_custom_rpc(&mut self, cx: &mut Context<Self>) {
        if self.rpc_busy {
            return;
        }
        let url = self
            .read_input(&self.custom_rpc_input, cx)
            .trim()
            .to_string();
        if url.is_empty() {
            self.rpc_err = Some(t("请输入 RPC 地址（以 https:// 开头）").into());
            cx.notify();
            return;
        }
        let chain = self.settings_chain;
        self.rpc_busy = true;
        self.rpc_err = None;
        self.rpc_seq += 1;
        let seq = self.rpc_seq;
        cx.notify();
        let task = self.service.evm_set_custom_rpc(chain, url);
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err(WalletError::other(t("后台任务已取消"))));
            let _ = this.update(cx, |this, cx| {
                if this.rpc_seq != seq {
                    return;
                }
                this.rpc_busy = false;
                match result {
                    Ok(()) => {
                        this.rpc_probes = None;
                        this.rpc_err = None;
                        this.rpc_info = Some(this.service.evm_rpc_info(this.settings_chain));
                        this.notify_toast(t("自定义 RPC 已验证并启用"), false, cx);
                        if this.evm_chain == chain {
                            this.refresh_evm(cx);
                        }
                    }
                    Err(e) => {
                        this.rpc_err = Some(e.to_string());
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn settings_clear_custom(&mut self, cx: &mut Context<Self>) {
        if self.rpc_busy {
            return;
        }
        let chain = self.settings_chain;
        self.service.evm_clear_custom_rpc(chain);
        self.rpc_probes = None;
        self.rpc_err = None;
        self.rpc_info = Some(self.service.evm_rpc_info(chain));
        self.notify_toast(t("已恢复自动选择 RPC 节点"), false, cx);
        if self.evm_chain == chain {
            self.refresh_evm(cx);
        }
    }

    pub(crate) fn render_settings(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let chain = self.settings_chain;
        let busy = self.rpc_busy;
        // Borrow the cached snapshot instead of cloning it every frame; only
        // build a fresh one when the cache is missing for this chain.
        let fallback_info;
        let info = match self.rpc_info.as_ref().filter(|i| i.chain == chain) {
            Some(info) => info,
            None => {
                fallback_info = self.service.evm_rpc_info(chain);
                &fallback_info
            }
        };
        let probes: Option<&[ProbedRpc]> = self.rpc_probes.as_deref();

        let chain_row = div().flex().flex_row().flex_wrap().gap_2().children(
            EvmChain::ALL.into_iter().enumerate().map(|(i, c)| {
                chip(
                    SharedString::from(format!("settings-chain-{i}")),
                    t(c.label()),
                    chain == c,
                    if c.is_testnet() {
                        theme::GREEN
                    } else {
                        theme::EVM
                    },
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.set_settings_chain(c, window, cx)
                }))
            }),
        );

        // ---- RPC card ----
        let custom_active = info.custom_override.is_some();
        let mut rpc_card = card()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(card_title(t("RPC 节点")))
                    .child(badge(
                        format!("Chain ID {}", chain.chain_id()),
                        theme::CARD_HOVER,
                        theme::TEXT_DIM,
                    ))
                    .child(if custom_active {
                        badge(t("自定义覆盖"), theme::WARN_SOFT, theme::WARN_TEXT)
                    } else {
                        badge(t("自动选择"), theme::ACCENT_SOFT, theme::ACCENT_TEXT)
                    }),
            )
            .child(muted(tf(
                "节点候选来自 chainlist.org，仅保留 HTTPS 地址，通过 eth_chainId 精确校验后才能使用，并按延迟排序。当前网络：{}。",
                &[t(chain.label())],
            )))
            .child(
                surface_box()
                    .child(faint(t("当前使用的 RPC")))
                    .child(mono(info.current_url.as_deref().unwrap_or(t("尚未选择"))))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(
                                small_button(
                                    "rpc-reprobe",
                                    if busy { t("测速中…") } else { t("重新拉取 chainlist 并测速") },
                                    !busy,
                                )
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.settings_reprobe(cx)
                                })),
                            )
                            .when(custom_active, |d| {
                                d.child(
                                    small_button("rpc-clear-custom", t("恢复自动选择"), !busy)
                                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                            this.settings_clear_custom(cx)
                                        })),
                                )
                            }),
                    ),
            )
            .child(section_title(t("自定义 RPC")))
            .child(faint(tf(
                "必须是 https:// 地址（本地测试允许 http://localhost），且节点实际 chainId 必须等于 {}。",
                &[&chain.chain_id().to_string()],
            )))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.custom_rpc_input).w_full()))
                    .child(
                        small_button(
                            "rpc-set-custom",
                            if busy { t("验证中…") } else { t("验证并使用") },
                            !busy,
                        )
                        .h(px(34.))
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.settings_set_custom_rpc(cx)
                        })),
                    ),
            )
            .when_some(self.rpc_err.as_deref(), |d, e| d.child(error_box(e)));

        // Candidate list / probe results
        rpc_card = rpc_card.child(section_title(t("候选节点与延迟")));
        match probes {
            Some(list) => {
                if list.is_empty() {
                    rpc_card = rpc_card.child(faint(t("没有通过 chainId 校验的节点。")));
                } else {
                    let rows: Vec<AnyElement> = list
                        .iter()
                        .enumerate()
                        .map(|(i, p)| {
                            let is_current = Some(&p.url) == info.current_url.as_ref();
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .px(px(10.))
                                .py(px(6.))
                                .rounded(px(6.))
                                .bg(rgb(if is_current {
                                    theme::ACCENT_SOFT
                                } else {
                                    theme::INPUT_BG
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .child(faint(format!("{:02}", i + 1)))
                                        .child(mono_dim(p.url.clone()).min_w(px(0.))),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .when(is_current, |d| {
                                            d.child(badge(t("当前"), theme::ACCENT, theme::WHITE))
                                        })
                                        .child(faint(format!("{} ms", p.latency_ms))),
                                )
                                .into_any_element()
                        })
                        .collect();
                    rpc_card = rpc_card.child(div().flex().flex_col().gap_1().children(rows));
                }
            }
            None => {
                rpc_card = rpc_card.child(div().flex().flex_col().gap_1().children(
                    info.candidates.iter().take(12).enumerate().map(|(i, url)| {
                        let is_current = info.current_url.as_deref() == Some(url.as_str());
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .px(px(10.))
                            .py(px(6.))
                            .rounded(px(6.))
                            .bg(rgb(if is_current {
                                theme::ACCENT_SOFT
                            } else {
                                theme::INPUT_BG
                            }))
                            .child(faint(format!("{:02}", i + 1)))
                            .child(mono_dim(url.clone()).min_w(px(0.)).flex_1())
                            .when(is_current, |d| {
                                d.child(badge(t("当前"), theme::ACCENT, theme::WHITE))
                            })
                            .into_any_element()
                    }),
                ));
                if info.candidates.is_empty() {
                    rpc_card = rpc_card.child(faint(t(
                        "尚无候选节点，点击「重新拉取 chainlist 并测速」。",
                    )));
                }
            }
        }

        // ---- Custom tokens card ----
        let custom_tokens = self.service.custom_tokens(chain);
        let mut token_card = card()
            .child(card_title(t("自定义 ERC-20 代币")))
            .child(muted(tf(
            "管理 {} 中手动导入的代币。内置代币（如 USDT/USDC）无需添加，可在 EVM 面板的「添加代币」中导入新的合约。",
            &[t(chain.short_label())],
        )));
        if custom_tokens.is_empty() {
            token_card = token_card.child(faint(t("当前网络暂无自定义代币。")));
        } else {
            let rows: Vec<AnyElement> = custom_tokens
                .into_iter()
                .enumerate()
                .map(|(i, tok)| {
                    let addr = tok.address.clone();
                    let ch = chain;
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px(px(12.))
                        .py(px(8.))
                        .rounded(px(8.))
                        .bg(rgb(theme::SURFACE))
                        .border_1()
                        .border_color(rgb(theme::BORDER))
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
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(tok.symbol.clone()),
                                        )
                                        .child(badge(
                                            format!("decimals {}", tok.decimals),
                                            theme::CARD_HOVER,
                                            theme::TEXT_DIM,
                                        )),
                                )
                                .child(mono_dim(tok.address.clone())),
                        )
                        .child(
                            small_button(
                                SharedString::from(format!("token-remove-{i}")),
                                t("移除"),
                                true,
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _, cx| {
                                    this.remove_custom_token(ch, addr.clone(), cx);
                                },
                            )),
                        )
                        .into_any_element()
                })
                .collect();
            token_card = token_card.child(div().flex().flex_col().gap_2().children(rows));
        }

        // ---- Solana RPC card ----
        let sol_net = self.settings_sol_network;
        let sol_fallback;
        let sol_info = match self.sol_rpc_info.as_ref().filter(|i| i.network == sol_net) {
            Some(info) => info,
            None => {
                sol_fallback = self.service.sol_rpc_info(sol_net);
                &sol_fallback
            }
        };
        let sol_busy = self.sol_rpc_busy;
        let sol_custom_active = sol_info.custom_override.is_some();
        let sol_net_row = div().flex().flex_row().flex_wrap().gap_2().children(
            SolNetwork::ALL.into_iter().enumerate().map(|(i, n)| {
                chip(
                    SharedString::from(format!("settings-sol-net-{i}")),
                    t(n.label()),
                    sol_net == n,
                    if n.is_testnet() {
                        theme::GREEN
                    } else {
                        theme::SOL
                    },
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.set_settings_sol_network(n, cx)
                }))
            }),
        );

        let mut sol_rpc_card = card()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(card_title(t("Solana RPC 节点")))
                    .child(if sol_custom_active {
                        badge(t("自定义覆盖"), theme::WARN_SOFT, theme::WARN_TEXT)
                    } else {
                        badge(t("自动选择"), theme::ACCENT_SOFT, theme::ACCENT_TEXT)
                    }),
            )
            .child(sol_net_row)
            .child(faint(t(
                "设置页的网络选择仅影响本页；Solana 面板的网络请在面板顶部切换。",
            )))
            .child(muted(tf(
                "节点候选为 Solana 公共 RPC，已通过 genesis hash 校验，并按延迟排序。当前网络：{}。",
                &[t(sol_net.label())],
            )))
            .child(
                surface_box()
                    .child(faint(t("当前使用的 RPC")))
                    .child(mono(
                        sol_info.current_url.as_deref().unwrap_or(t("尚未选择")),
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(
                                small_button(
                                    "sol-rpc-reprobe",
                                    if sol_busy {
                                        t("测速中…")
                                    } else {
                                        t("重新测速")
                                    },
                                    !sol_busy,
                                )
                                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                    this.sol_settings_reprobe(cx)
                                })),
                            )
                            .when(sol_custom_active, |d| {
                                d.child(
                                    small_button(
                                        "sol-rpc-clear-custom",
                                        t("恢复自动选择"),
                                        !sol_busy,
                                    )
                                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.sol_settings_clear_custom(cx)
                                    })),
                                )
                            }),
                    ),
            )
            .child(section_title(t("自定义 RPC")))
            .child(faint(t(
                "必须是 https:// 地址（本地测试允许 http://localhost），且节点必须返回与所选网络一致的 genesis hash。",
            )))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(div().flex_1().child(Input::new(&self.sol_rpc_input).w_full()))
                    .child(
                        small_button(
                            "sol-rpc-set-custom",
                            if sol_busy {
                                t("验证中…")
                            } else {
                                t("验证并使用")
                            },
                            !sol_busy,
                        )
                        .h(px(34.))
                        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                            this.sol_settings_set_custom_rpc(cx)
                        })),
                    ),
            )
            .when_some(self.sol_rpc_err.as_deref(), |d, e| d.child(error_box(e)));

        sol_rpc_card = sol_rpc_card.child(section_title(t("候选节点与延迟")));
        match self.sol_probes.as_deref() {
            Some(list) => {
                if list.is_empty() {
                    sol_rpc_card =
                        sol_rpc_card.child(faint(t("没有通过 genesis hash 校验的节点。")));
                } else {
                    let rows: Vec<AnyElement> = list
                        .iter()
                        .enumerate()
                        .map(|(i, p)| {
                            let is_current = Some(&p.url) == sol_info.current_url.as_ref();
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .px(px(10.))
                                .py(px(6.))
                                .rounded(px(6.))
                                .bg(rgb(if is_current {
                                    theme::ACCENT_SOFT
                                } else {
                                    theme::INPUT_BG
                                }))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .flex_1()
                                        .min_w(px(0.))
                                        .child(faint(format!("{:02}", i + 1)))
                                        .child(mono_dim(p.url.clone()).min_w(px(0.))),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .when(is_current, |d| {
                                            d.child(badge(t("当前"), theme::ACCENT, theme::WHITE))
                                        })
                                        .child(faint(format!("{} ms", p.latency_ms))),
                                )
                                .into_any_element()
                        })
                        .collect();
                    sol_rpc_card =
                        sol_rpc_card.child(div().flex().flex_col().gap_1().children(rows));
                }
            }
            None => {
                sol_rpc_card = sol_rpc_card.child(
                    div().flex().flex_col().gap_1().children(
                        sol_info
                            .candidates
                            .iter()
                            .take(12)
                            .enumerate()
                            .map(|(i, url)| {
                                let is_current =
                                    sol_info.current_url.as_deref() == Some(url.as_str());
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .px(px(10.))
                                    .py(px(6.))
                                    .rounded(px(6.))
                                    .bg(rgb(if is_current {
                                        theme::ACCENT_SOFT
                                    } else {
                                        theme::INPUT_BG
                                    }))
                                    .child(faint(format!("{:02}", i + 1)))
                                    .child(mono_dim(url.clone()).min_w(px(0.)).flex_1())
                                    .when(is_current, |d| {
                                        d.child(badge(t("当前"), theme::ACCENT, theme::WHITE))
                                    })
                                    .into_any_element()
                            }),
                    ),
                );
                if sol_info.candidates.is_empty() {
                    sol_rpc_card = sol_rpc_card.child(faint(t("暂无候选节点，点击「重新测速」")));
                }
            }
        }

        // ---- Custom SPL tokens card ----
        let sol_custom_tokens = self.service.custom_sol_tokens(sol_net);
        let mut sol_token_card = card()
            .child(card_title(t("自定义 SPL 代币")))
            .child(muted(tf(
                "管理 {} 中手动导入的 SPL 代币（按铸造地址）。USDT/USDC 等内置代币无需添加，可在 Solana 面板的「添加代币」中导入新的铸造地址。",
                &[t(sol_net.label())],
            )));
        if sol_custom_tokens.is_empty() {
            sol_token_card = sol_token_card.child(faint(t("当前网络暂无自定义 SPL 代币。")));
        } else {
            let rows: Vec<AnyElement> = sol_custom_tokens
                .into_iter()
                .enumerate()
                .map(|(i, tok)| {
                    let mint = tok.mint.clone();
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .px(px(12.))
                        .py(px(8.))
                        .rounded(px(8.))
                        .bg(rgb(theme::SURFACE))
                        .border_1()
                        .border_color(rgb(theme::BORDER))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .min_w(px(0.))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(tok.symbol.clone()),
                                        )
                                        .child(badge(
                                            format!("decimals {}", tok.decimals),
                                            theme::CARD_HOVER,
                                            theme::TEXT_DIM,
                                        )),
                                )
                                .child(mono_dim(tok.mint.clone())),
                        )
                        .child(
                            small_button(
                                SharedString::from(format!("sol-token-remove-{i}")),
                                t("移除"),
                                true,
                            )
                            .on_click(cx.listener(
                                move |this, _: &ClickEvent, _, cx| {
                                    this.remove_custom_sol_token(sol_net, mint.clone(), cx);
                                },
                            )),
                        )
                        .into_any_element()
                })
                .collect();
            sol_token_card = sol_token_card.child(div().flex().flex_col().gap_2().children(rows));
        }

        // ---- About / data card ----
        let data_dir = self.service.data_dir().display().to_string();
        let about_card = card()
            .child(card_title(t("数据与安全")))
            .child(
                surface_box()
                    .child(kv(t("数据目录"), data_dir))
                    .child(kv(
                        t("加密方式"),
                        t("助记词与 passphrase 使用 Argon2id (64 MiB, t=3) 派生密钥，AES-256-GCM 加密后保存为 keystore.json；密码不落盘。").to_string(),
                    ))
                    .child(kv(
                        t("本地记录"),
                        t("settings.json 保存网络选择、RPC 配置与自定义代币；history.json 仅保存本机发起的发送记录。均不含私钥或助记词。").to_string(),
                    ))
                    .child(kv(t("BTC 数据来源"), t("UTXO、推荐费率与广播均通过 mempool.space（主网 / Testnet4）。").to_string()))
                    .child(kv(t("EVM 节点来源"), t("chainlist.org 的 rpcs.json，每 24 小时自动更新一次。").to_string()))
                    .child(kv(t("Solana 节点来源"), t("Solana 公共 RPC（主网 / Devnet），通过 getGenesisHash 校验网络与延迟。").to_string()))
                    .child(kv(t("版本"), "GPWallet 0.1.0".into())),
            );

        let current_lang = i18n::current();
        let lang_card = card()
            .child(card_title(t("语言")))
            .child(muted(t("界面语言")))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .child(
                        chip(
                            "settings-lang-zh",
                            Lang::Zh.native_name(),
                            current_lang == Lang::Zh,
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
                            "settings-lang-en",
                            Lang::En.native_name(),
                            current_lang == Lang::En,
                            theme::ACCENT,
                        )
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, window, cx| {
                                this.set_language(Lang::En, window, cx)
                            },
                        )),
                    ),
            );

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(page_header(t("设置"), chain_row))
            .child(lang_card)
            .child(rpc_card)
            .child(token_card)
            .child(sol_rpc_card)
            .child(sol_token_card)
            .child(about_card)
            .into_any_element()
    }
}

fn kv(label: &str, value: String) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(faint(label.to_string()))
        .child(
            div()
                .text_sm()
                .text_color(rgb(theme::TEXT_DIM))
                .child(value),
        )
}
