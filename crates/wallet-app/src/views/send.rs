//! Send overlay shared by BTC and EVM: form → confirmation → broadcast result.

use gpui_kit::component::input::Input;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use wallet_core::btc::BtcNetwork;
use wallet_core::evm::EvmChain;
use wallet_core::service::evm::{AssetKind, EvmFeeTier, EvmFeeTierDto};
use wallet_core::WalletError;

use crate::app::{SendMode, SendOutcome, SendState, WalletApp};
use crate::theme;
use crate::widgets;
use crate::widgets::*;

fn net_badge(net: BtcNetwork) -> Div {
    if net.is_testnet() {
        badge(
            "Bitcoin Testnet4 · 测试网",
            theme::GREEN_SOFT,
            theme::GREEN_TEXT,
        )
    } else {
        badge("Bitcoin Mainnet · 主网", theme::BTC_SOFT, theme::BTC)
    }
}

fn evm_badge(chain: EvmChain) -> Div {
    if chain.is_testnet() {
        badge(
            format!("{} · 测试网", chain.short_label()),
            theme::GREEN_SOFT,
            theme::GREEN_TEXT,
        )
    } else {
        badge(
            format!("{} · 主网", chain.short_label()),
            theme::EVM_SOFT,
            theme::EVM_TEXT,
        )
    }
}

impl WalletApp {
    pub(crate) fn open_btc_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let kind = self.btc_kind;
        self.send = Some(SendState {
            mode: SendMode::Btc { kind },
            busy: false,
            error: None,
            btc_draft: None,
            evm_draft: None,
            btc_prepared: None,
            evm_prepared: None,
            outcome: None,
            busy_label: String::new(),
        });
        self.btc_fee_choice = 1;
        self.send_seq += 1;
        self.clear_input(&self.send_to_input, window, cx);
        self.clear_input(&self.send_amount_input, window, cx);
        self.clear_input(&self.send_fee_input, window, cx);
        if self.btc_fees.is_none() {
            self.refresh_btc_fees(cx);
        }
        cx.notify();
    }

    pub(crate) fn open_evm_send(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        asset: AssetKind,
        symbol: String,
    ) {
        let chain = self.evm_chain;
        self.send = Some(SendState {
            mode: SendMode::Evm {
                chain,
                asset,
                symbol,
            },
            busy: false,
            error: None,
            btc_draft: None,
            evm_draft: None,
            btc_prepared: None,
            evm_prepared: None,
            outcome: None,
            busy_label: String::new(),
        });
        self.send_seq += 1;
        self.evm_fee_choice = 1;
        self.evm_fees = None;
        self.evm_fees_err = None;
        self.clear_input(&self.send_to_input, window, cx);
        self.clear_input(&self.send_amount_input, window, cx);
        self.clear_input(&self.send_fee_input, window, cx);
        self.refresh_evm_fees(cx);
        cx.notify();
    }

    pub(crate) fn close_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = &self.send {
            if s.busy {
                return;
            }
        }
        self.send = None;
        self.send_seq += 1;
        self.clear_input(&self.send_to_input, window, cx);
        self.clear_input(&self.send_amount_input, window, cx);
        self.clear_input(&self.send_fee_input, window, cx);
        cx.notify();
    }

    pub(crate) fn send_back_to_form(&mut self, cx: &mut Context<Self>) {
        if let Some(s) = self.send.as_mut() {
            if s.busy || s.outcome.is_some() {
                return;
            }
            s.btc_draft = None;
            s.evm_draft = None;
            s.btc_prepared = None;
            s.evm_prepared = None;
            s.error = None;
        }
        cx.notify();
    }

    pub(crate) fn set_btc_fee_choice(&mut self, choice: usize, cx: &mut Context<Self>) {
        if self.send.as_ref().is_some_and(|s| s.busy) {
            return;
        }
        self.btc_fee_choice = choice;
        if let Some(s) = self.send.as_mut() {
            s.error = None;
        }
        cx.notify();
    }

    pub(crate) fn set_evm_fee_choice(&mut self, choice: usize, cx: &mut Context<Self>) {
        if self.send.as_ref().is_some_and(|s| s.busy) {
            return;
        }
        self.evm_fee_choice = choice;
        if let Some(s) = self.send.as_mut() {
            s.error = None;
            s.evm_draft = None;
            s.evm_prepared = None;
        }
        cx.notify();
    }

    fn evm_selected_tier(&self) -> EvmFeeTier {
        match self.evm_fee_choice {
            0 => EvmFeeTier::Slow,
            1 => EvmFeeTier::Standard,
            _ => EvmFeeTier::Fast,
        }
    }

    fn btc_selected_fee_rate(&self, cx: &Context<Self>) -> std::result::Result<u64, String> {
        match self.btc_fee_choice {
            0..=2 => {
                let Some(f) = &self.btc_fees else {
                    return Err("推荐费率尚未加载完成，请稍候重试或选择自定义费率".into());
                };
                Ok(match self.btc_fee_choice {
                    0 => f.fastest,
                    1 => f.half_hour,
                    _ => f.hour,
                })
            }
            _ => {
                let raw = self.read_input(&self.send_fee_input, cx).trim().to_string();
                let v = raw
                    .parse::<u64>()
                    .map_err(|_| "自定义费率必须是整数（sat/vB）".to_string())?;
                if v == 0 || v > 100_000 {
                    return Err("费率必须在 1–100000 sat/vB 之间".into());
                }
                Ok(v)
            }
        }
    }

    fn set_send_error(&mut self, msg: String) {
        if let Some(s) = self.send.as_mut() {
            s.error = Some(msg);
        }
    }

    pub(crate) fn btc_max_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(send) = &self.send else { return };
        if send.busy {
            return;
        }
        let SendMode::Btc { kind } = send.mode else {
            return;
        };
        let rate = match self.btc_selected_fee_rate(cx) {
            Ok(r) => r,
            Err(e) => {
                self.set_send_error(e);
                cx.notify();
                return;
            }
        };
        let to = self.read_input(&self.send_to_input, cx).trim().to_string();
        if to.is_empty() {
            self.set_send_error("请先填写收款地址，再计算最大可发送金额".into());
            cx.notify();
            return;
        }
        self.send_seq += 1;
        let seq = self.send_seq;
        if let Some(s) = self.send.as_mut() {
            s.busy = true;
            s.busy_label = "正在计算最大金额…".into();
            s.error = None;
        }
        cx.notify();
        let network = self.btc_network;
        let task = self.service.btc_max_amount(network, kind, to, rate);
        cx.spawn_in(window, async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err(WalletError::other("后台任务已取消")));
            let _ = this.update_in(cx, |this, window, cx| {
                if this.send_seq != seq {
                    return;
                }
                let Some(s) = this.send.as_mut() else { return };
                s.busy = false;
                match result {
                    Ok(amount) => {
                        s.error = None;
                        this.send_amount_input
                            .update(cx, |state, cx| state.set_value(amount, window, cx));
                    }
                    Err(e) => s.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn evm_max_click(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(send) = &self.send else { return };
        if send.busy {
            return;
        }
        let SendMode::Evm { chain, asset, .. } = &send.mode else {
            return;
        };
        let chain = *chain;
        let asset = asset.clone();
        self.send_seq += 1;
        let seq = self.send_seq;
        if let Some(s) = self.send.as_mut() {
            s.busy = true;
            s.busy_label = "正在计算最大金额…".into();
            s.error = None;
        }
        cx.notify();
        let task = self
            .service
            .evm_max_amount(chain, asset, self.evm_selected_tier());
        cx.spawn_in(window, async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err(WalletError::other("后台任务已取消")));
            let _ = this.update_in(cx, |this, window, cx| {
                if this.send_seq != seq {
                    return;
                }
                let Some(s) = this.send.as_mut() else { return };
                s.busy = false;
                match result {
                    Ok(amount) => {
                        s.error = None;
                        this.send_amount_input
                            .update(cx, |state, cx| state.set_value(amount, window, cx));
                    }
                    Err(e) => s.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn send_preview_click(&mut self, cx: &mut Context<Self>) {
        let Some(send) = &self.send else { return };
        if send.busy || send.outcome.is_some() {
            return;
        }
        let to = self.read_input(&self.send_to_input, cx).trim().to_string();
        let amount = self
            .read_input(&self.send_amount_input, cx)
            .trim()
            .to_string();
        if to.is_empty() {
            self.set_send_error("请输入收款地址".into());
            cx.notify();
            return;
        }
        if amount.is_empty() {
            self.set_send_error("请输入金额".into());
            cx.notify();
            return;
        }

        match &send.mode {
            SendMode::Btc { kind } => {
                let kind = *kind;
                let rate = match self.btc_selected_fee_rate(cx) {
                    Ok(r) => r,
                    Err(e) => {
                        self.set_send_error(e);
                        cx.notify();
                        return;
                    }
                };
                let network = self.btc_network;
                self.send_seq += 1;
                let seq = self.send_seq;
                if let Some(s) = self.send.as_mut() {
                    s.busy = true;
                    s.busy_label = "正在获取 UTXO 并计算手续费…".into();
                    s.error = None;
                }
                cx.notify();
                let task = self
                    .service
                    .btc_preview_send(network, kind, to, amount, rate);
                cx.spawn(async move |this, cx| {
                    let result = task
                        .await
                        .unwrap_or_else(|_| Err(WalletError::other("后台任务已取消")));
                    let _ = this.update(cx, |this, cx| {
                        if this.send_seq != seq {
                            return;
                        }
                        let Some(s) = this.send.as_mut() else { return };
                        s.busy = false;
                        match result {
                            Ok(draft) => {
                                s.error = None;
                                s.btc_draft = Some(draft);
                                s.btc_prepared = None;
                            }
                            Err(e) => s.error = Some(e.to_string()),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            SendMode::Evm {
                chain,
                asset,
                symbol,
                ..
            } => {
                let chain = *chain;
                let asset = asset.clone();
                let symbol = symbol.clone();
                self.send_seq += 1;
                let seq = self.send_seq;
                if let Some(s) = self.send.as_mut() {
                    s.busy = true;
                    s.busy_label = format!("正在估算 {symbol} 交易手续费…");
                    s.error = None;
                }
                cx.notify();
                let task = self.service.evm_preview_send(
                    chain,
                    asset,
                    to,
                    amount,
                    self.evm_selected_tier(),
                );
                cx.spawn(async move |this, cx| {
                    let result = task
                        .await
                        .unwrap_or_else(|_| Err(WalletError::other("后台任务已取消")));
                    let _ = this.update(cx, |this, cx| {
                        if this.send_seq != seq {
                            return;
                        }
                        let Some(s) = this.send.as_mut() else { return };
                        s.busy = false;
                        match result {
                            Ok(draft) => {
                                s.error = None;
                                s.evm_draft = Some(draft);
                                s.evm_prepared = None;
                            }
                            Err(e) => s.error = Some(e.to_string()),
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
    }

    pub(crate) fn send_confirm_click(&mut self, cx: &mut Context<Self>) {
        let Some(send) = &self.send else { return };
        if send.busy || send.outcome.is_some() {
            return;
        }
        let btc_draft = send.btc_draft.clone();
        let evm_draft = send.evm_draft.clone();
        let btc_prepared = send.btc_prepared.clone();
        let evm_prepared = send.evm_prepared.clone();

        if btc_draft.is_some() || btc_prepared.is_some() {
            self.send_seq += 1;
            let seq = self.send_seq;
            if let Some(s) = self.send.as_mut() {
                s.busy = true;
                s.busy_label = if btc_prepared.is_some() {
                    "正在重新广播交易…".into()
                } else {
                    "正在签名并广播交易…".into()
                };
                s.error = None;
            }
            cx.notify();
            let service = self.service.clone();
            cx.spawn(async move |this, cx| {
                // Prepare once, retain the signed tx: later retries resend the same bytes.
                let prepared = match btc_prepared {
                    Some(p) => p,
                    None => {
                        let Some(draft) = btc_draft else { return };
                        let res = service
                            .btc_prepare_send(draft)
                            .await
                            .unwrap_or_else(|_| Err(WalletError::other("后台任务已取消")));
                        match res {
                            Ok(p) => {
                                let stored = p.clone();
                                let ok = this
                                    .update(cx, |this, cx| {
                                        if this.send_seq != seq {
                                            return false;
                                        }
                                        if let Some(s) = this.send.as_mut() {
                                            s.btc_prepared = Some(stored);
                                            s.busy_label = "正在广播交易…".into();
                                            cx.notify();
                                        }
                                        true
                                    })
                                    .unwrap_or(false);
                                if !ok {
                                    return;
                                }
                                p
                            }
                            Err(e) => {
                                let _ = this.update(cx, |this, cx| {
                                    if this.send_seq != seq {
                                        return;
                                    }
                                    if let Some(s) = this.send.as_mut() {
                                        s.busy = false;
                                        s.error = Some(e.to_string());
                                        cx.notify();
                                    }
                                });
                                return;
                            }
                        }
                    }
                };
                let result = service
                    .btc_broadcast(prepared)
                    .await
                    .unwrap_or_else(|_| Err(WalletError::other("后台任务已取消")));
                let _ = this.update(cx, |this, cx| {
                    if this.send_seq != seq {
                        return;
                    }
                    let Some(s) = this.send.as_mut() else { return };
                    s.busy = false;
                    match result {
                        Ok(res) => {
                            s.error = None;
                            s.outcome = Some(SendOutcome {
                                txid: res.txid.clone(),
                                explorer_url: res.explorer_url.clone(),
                                lines: vec![
                                    ("手续费".into(), format!("{} sat", res.fee_sat)),
                                    (
                                        "找零".into(),
                                        format!(
                                            "{} BTC",
                                            fmt_units(&res.change_sat.to_string(), 8)
                                        ),
                                    ),
                                    ("虚拟大小".into(), format!("{} vB", res.vsize)),
                                ],
                            });
                            this.refresh_history(cx);
                            this.refresh_btc_balances(cx);
                        }
                        Err(e) => s.error = Some(e.to_string()),
                    }
                    cx.notify();
                });
            })
            .detach();
        } else if evm_draft.is_some() || evm_prepared.is_some() {
            let native = evm_draft
                .as_ref()
                .map(|d| d.chain.native_symbol().to_string())
                .or_else(|| {
                    evm_prepared
                        .as_ref()
                        .map(|p| p.chain.native_symbol().to_string())
                })
                .unwrap_or_default();
            self.send_seq += 1;
            let seq = self.send_seq;
            if let Some(s) = self.send.as_mut() {
                s.busy = true;
                s.busy_label = if evm_prepared.is_some() {
                    "正在重新广播交易…".into()
                } else {
                    "正在签名并广播交易…".into()
                };
                s.error = None;
            }
            cx.notify();
            let service = self.service.clone();
            cx.spawn(async move |this, cx| {
                let prepared = match evm_prepared {
                    Some(p) => p,
                    None => {
                        let Some(draft) = evm_draft else { return };
                        let res = service
                            .evm_prepare_send(draft)
                            .await
                            .unwrap_or_else(|_| Err(WalletError::other("后台任务已取消")));
                        match res {
                            Ok(p) => {
                                let stored = p.clone();
                                let ok = this
                                    .update(cx, |this, cx| {
                                        if this.send_seq != seq {
                                            return false;
                                        }
                                        if let Some(s) = this.send.as_mut() {
                                            s.evm_prepared = Some(stored);
                                            s.busy_label = "正在广播交易…".into();
                                            cx.notify();
                                        }
                                        true
                                    })
                                    .unwrap_or(false);
                                if !ok {
                                    return;
                                }
                                p
                            }
                            Err(e) => {
                                let _ = this.update(cx, |this, cx| {
                                    if this.send_seq != seq {
                                        return;
                                    }
                                    if let Some(s) = this.send.as_mut() {
                                        s.busy = false;
                                        s.error = Some(e.to_string());
                                        cx.notify();
                                    }
                                });
                                return;
                            }
                        }
                    }
                };
                let result = service
                    .evm_broadcast(prepared)
                    .await
                    .unwrap_or_else(|_| Err(WalletError::other("后台任务已取消")));
                let _ = this.update(cx, |this, cx| {
                    if this.send_seq != seq {
                        return;
                    }
                    let Some(s) = this.send.as_mut() else { return };
                    s.busy = false;
                    match result {
                        Ok(res) => {
                            s.error = None;
                            s.outcome = Some(SendOutcome {
                                txid: res.txid.clone(),
                                explorer_url: res.explorer_url.clone(),
                                lines: vec![
                                    (
                                        "手续费上限".into(),
                                        format!(
                                            "{} {}（实际以链上 Gas 用量为准）",
                                            fmt_units(&res.max_fee_wei, 18),
                                            native
                                        ),
                                    ),
                                    ("Gas Limit".into(), format!("{}", res.gas_limit)),
                                    ("Nonce".into(), format!("{}", res.nonce)),
                                ],
                            });
                            this.refresh_history(cx);
                            this.refresh_evm(cx);
                        }
                        Err(e) => s.error = Some(e.to_string()),
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn available_line(&self) -> Option<String> {
        let send = self.send.as_ref()?;
        match &send.mode {
            SendMode::Btc { kind } => {
                let bal = self
                    .btc_balances
                    .as_ref()?
                    .iter()
                    .find(|b| b.kind == *kind)?;
                Some(format!(
                    "可用（已确认）：{} BTC",
                    fmt_units(&bal.confirmed_sat.to_string(), 8)
                ))
            }
            SendMode::Evm {
                chain,
                asset,
                symbol,
                ..
            } => {
                let dto = self.evm_assets.as_ref().filter(|a| a.chain == *chain)?;
                let a = dto.assets.iter().find(|a| &a.asset == asset)?;
                Some(format!("可用：{} {}", a.balance, symbol))
            }
        }
    }

    fn render_send_form(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(send) = self.send.as_ref() else {
            return div().into_any_element();
        };
        let busy = send.busy;
        let busy_label = send.busy_label.as_str();

        let (title, title_badge): (String, AnyElement) = match &send.mode {
            SendMode::Btc { kind } => (
                "发送 BTC".to_string(),
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(net_badge(self.btc_network))
                    .child(badge(kind.short_label(), theme::BTC_SOFT, theme::BTC))
                    .into_any_element(),
            ),
            SendMode::Evm { chain, symbol, .. } => (
                format!("发送 {symbol}"),
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(evm_badge(*chain))
                    .into_any_element(),
            ),
        };

        let mut c = card()
            .w(px(600.))
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(page_title(title))
                    .child(title_badge),
            )
            .child(field_label("收款地址"))
            .child(Input::new(&self.send_to_input).w_full());

        if let Some(line) = self.available_line() {
            c = c.child(faint(line));
        }

        let is_btc = matches!(send.mode, SendMode::Btc { .. });
        let max_id: &'static str = if is_btc { "btc-max" } else { "evm-max" };

        c = c.child(field_label("金额")).child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(&self.send_amount_input).w_full()),
                )
                .child(
                    small_button(max_id, if busy { "计算中…" } else { "最大" }, !busy)
                        .h(px(34.))
                        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            if is_btc {
                                this.btc_max_click(window, cx);
                            } else {
                                this.evm_max_click(window, cx);
                            }
                        })),
                ),
        );

        if is_btc {
            let fees = self.btc_fees.as_ref();
            let choice = self.btc_fee_choice;
            let labels = ["最快", "半小时", "1 小时", "自定义"];
            let values: [Option<u64>; 3] = match fees {
                Some(f) => [Some(f.fastest), Some(f.half_hour), Some(f.hour)],
                None => [None, None, None],
            };
            let fee_row = div().flex().flex_row().flex_wrap().gap_2().children(
                labels.iter().enumerate().map(|(i, label)| {
                    let text = match values.get(i).copied().flatten() {
                        Some(v) => format!("{label} {v} sat/vB"),
                        None if i < 3 => format!("{label} --"),
                        None => (*label).to_string(),
                    };
                    chip(
                        SharedString::from(format!("fee-choice-{i}")),
                        text,
                        choice == i,
                        theme::ACCENT,
                    )
                    .on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| this.set_btc_fee_choice(i, cx),
                    ))
                }),
            );
            c = c
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(field_label("手续费费率 (sat/vB)"))
                        .when(fees.is_none(), |d| {
                            d.child(
                                small_button("btc-fees-retry", "获取推荐费率", !busy).on_click(
                                    cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.refresh_btc_fees(cx)
                                    }),
                                ),
                            )
                        }),
                )
                .child(fee_row);
            if choice == 3 {
                c = c.child(Input::new(&self.send_fee_input).w_full());
            }
            if let Some(err) = &self.btc_fees_err {
                c = c.child(faint(format!("推荐费率获取失败：{err}")));
            }
        } else {
            let fees = self.evm_fees.as_ref().filter(|f| match &send.mode {
                SendMode::Evm { chain, .. } => f.chain == *chain,
                _ => false,
            });
            let choice = self.evm_fee_choice;
            let labels = ["慢", "标准", "快"];
            let tier_dtos: [Option<&EvmFeeTierDto>; 3] = match fees {
                Some(f) => [f.tiers.first(), f.tiers.get(1), f.tiers.get(2)],
                None => [None, None, None],
            };
            let fee_row = div().flex().flex_row().flex_wrap().gap_2().children(
                labels.iter().enumerate().map(|(i, label)| {
                    let text = match tier_dtos[i] {
                        Some(t) => {
                            format!("{} {} gwei", label, fmt_units(&t.max_fee_per_gas_wei, 9))
                        }
                        None => format!("{label} --"),
                    };
                    chip(
                        SharedString::from(format!("evm-fee-choice-{i}")),
                        text,
                        choice == i,
                        theme::ACCENT,
                    )
                    .on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| this.set_evm_fee_choice(i, cx),
                    ))
                }),
            );
            c = c
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(field_label("手续费单价 (gwei / gas)"))
                        .when(fees.is_none(), |d| {
                            d.child(
                                small_button("evm-fees-retry", "获取手续费", !busy).on_click(
                                    cx.listener(|this, _: &ClickEvent, _, cx| {
                                        this.refresh_evm_fees(cx)
                                    }),
                                ),
                            )
                        }),
                )
                .child(fee_row)
                .child(faint(
                    "三档单价来自当前 RPC（EIP-1559 feeHistory 或 gasPrice），实际费用按链上 Gas 用量结算。",
                ));
            if let Some(err) = &self.evm_fees_err {
                c = c.child(faint(format!("手续费获取失败：{err}")));
            }
        }

        c = c
            .when_some(send.error.as_deref(), |d, e| d.child(error_box(e)))
            .child(
                action_row()
                    .child(secondary_button("send-cancel", "取消", !busy).on_click(
                        cx.listener(|this, _: &ClickEvent, window, cx| this.close_send(window, cx)),
                    ))
                    .child(
                        primary_button(
                            "send-next",
                            if busy { busy_label } else { "下一步" },
                            !busy,
                        )
                        .on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| this.send_preview_click(cx)),
                        ),
                    ),
            );

        c.into_any_element()
    }

    fn render_send_confirm(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(send) = self.send.as_ref() else {
            return div().into_any_element();
        };
        let busy = send.busy;
        let busy_label = send.busy_label.as_str();

        let mut c = card().w(px(620.)).shadow_lg();
        if let Some(d) = &send.btc_draft {
            c = c
                .child(page_header(
                    "确认交易",
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(net_badge(d.network))
                        .child(badge(d.kind.short_label(), theme::BTC_SOFT, theme::BTC)),
                ))
                .child(
                    surface_box()
                        .child(kv_row("发送资产", "BTC", false))
                        .child(kv_row("收款地址", d.to.clone(), true))
                        .child(kv_row(
                            "金额",
                            format!("{} BTC", fmt_units(&d.amount_sat.to_string(), 8)),
                            false,
                        ))
                        .child(kv_row(
                            "手续费费率",
                            format!("{} sat/vB", d.fee_rate),
                            false,
                        ))
                        .child(kv_row("预估手续费", format!("{} sat", d.fee_sat), false))
                        .child(kv_row(
                            "找零",
                            format!("{} BTC", fmt_units(&d.change_sat.to_string(), 8)),
                            false,
                        ))
                        .child(kv_row(
                            "合计支出",
                            format!("{} BTC", fmt_units(&d.total_sat.to_string(), 8)),
                            false,
                        ))
                        .child(kv_row(
                            "输入 / 预估虚拟大小",
                            format!("{} 个输入 · {} vB", d.input_count, d.vsize),
                            false,
                        )),
                );
        } else if let Some(d) = &send.evm_draft {
            let native = d.chain.native_symbol();
            c = c
                .child(page_header(
                    "确认交易",
                    div()
                        .flex()
                        .flex_row()
                        .gap_2()
                        .child(evm_badge(d.chain))
                        .when(matches!(d.asset, AssetKind::Erc20 { .. }), |x| {
                            x.child(badge("ERC-20", theme::EVM_SOFT, theme::EVM_TEXT))
                        }),
                ))
                .child({
                    let mut box_el =
                        surface_box().child(kv_row("发送资产", d.symbol.clone(), false));
                    if let AssetKind::Erc20 { address } = &d.asset {
                        box_el = box_el.child(kv_row("代币合约", address.clone(), true));
                    }
                    box_el
                        .child(kv_row("收款地址", d.to.clone(), true))
                        .child(kv_row("金额", format!("{} {}", d.amount, d.symbol), false))
                        .child(kv_row("网络", d.chain.label().to_string(), false))
                        .child(kv_row("费用模式", d.fee_mode.clone(), false))
                        .child(kv_row("Gas Limit", format!("{}", d.gas_limit), false))
                        .child(kv_row(
                            "最大 Gas 价格",
                            format!("{} gwei", fmt_units(&d.max_fee_per_gas_wei, 9)),
                            false,
                        ))
                        .child(kv_row(
                            "手续费上限",
                            format!("{} {}", fmt_units(&d.max_total_fee_wei, 18), native),
                            false,
                        ))
                        .child(kv_row("RPC 节点", d.rpc_url.clone(), true))
                });
        }

        c = c
            .child(warn_box(
                "请仔细核对收款地址与金额：链上交易广播后不可撤销。",
            ))
            .when_some(send.error.as_deref(), |x, e| x.child(error_box(e)))
            .child(
                action_row()
                    .child(
                        secondary_button("confirm-back", "返回修改", !busy).on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| this.send_back_to_form(cx)),
                        ),
                    )
                    .child(
                        primary_button(
                            "confirm-send",
                            if busy {
                                busy_label
                            } else if send.error.is_some() {
                                if send.btc_prepared.is_some() || send.evm_prepared.is_some() {
                                    "重新广播"
                                } else {
                                    "重试"
                                }
                            } else {
                                "确认签名并广播"
                            },
                            !busy,
                        )
                        .on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| this.send_confirm_click(cx)),
                        ),
                    ),
            );
        c.into_any_element()
    }

    fn render_send_result(&self, outcome: &SendOutcome, cx: &mut Context<Self>) -> AnyElement {
        let txid = outcome.txid.clone();
        let txid_copy = txid.clone();
        let url_open = outcome.explorer_url.clone();

        let lines = div().flex().flex_col().gap_2().children(
            outcome
                .lines
                .iter()
                .map(|(k, v)| kv_row(k, v.clone(), false)),
        );

        card()
            .w(px(620.))
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(page_title("交易已广播"))
                    .child(badge(
                        "已提交 · 等待确认",
                        theme::GREEN_SOFT,
                        theme::GREEN_TEXT,
                    )),
            )
            .child(muted("交易已发送至网络。状态会自动更新到「发送记录」。"))
            .child(
                surface_box()
                    .child(faint("交易 ID (Txid)"))
                    .child(mono(txid.clone()))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap_2()
                            .child(
                                small_button("result-copy-txid", "复制 Txid", true).on_click(
                                    cx.listener(move |this, _: &ClickEvent, _, cx| {
                                        let text = txid_copy.clone();
                                        this.copy(&text, "交易 ID", cx);
                                    }),
                                ),
                            )
                            .child(
                                small_button("result-open", "在区块浏览器中查看 ↗", true).on_click(
                                    cx.listener(move |_, _: &ClickEvent, _, cx| {
                                        widgets::open_url(cx, &url_open);
                                    }),
                                ),
                            ),
                    )
                    .child(lines),
            )
            .child(div().flex().flex_row().justify_end().child(
                primary_button("result-done", "完成", true).on_click(
                    cx.listener(|this, _: &ClickEvent, window, cx| this.close_send(window, cx)),
                ),
            ))
            .into_any_element()
    }

    pub(crate) fn render_send_overlay(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(send) = self.send.as_ref() else {
            return div().into_any_element();
        };
        let content: AnyElement = if let Some(outcome) = &send.outcome {
            self.render_send_result(outcome, cx)
        } else if send.btc_draft.is_some() || send.evm_draft.is_some() {
            self.render_send_confirm(cx)
        } else {
            self.render_send_form(cx)
        };

        overlay_backdrop("send-backdrop", content).into_any_element()
    }
}
