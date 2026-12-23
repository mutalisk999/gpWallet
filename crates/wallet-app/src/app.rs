//! Root application entity: state, async task wiring and screen shell.

use std::time::Duration;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollbarMode;
use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::*;
use wallet_core::btc::BtcNetwork;
use wallet_core::evm::chainlist::ProbedRpc;
use wallet_core::evm::EvmChain;
use wallet_core::hd::BtcAddressType;
use wallet_core::history::{ChainKind, SendRecord};
use wallet_core::i18n::{self, t, tf, Lang};
use wallet_core::service::btc::{
    BtcAccountDto, BtcAddressBalanceDto, BtcDraft, BtcFeesDto, BtcPrepared,
};
use wallet_core::service::evm::{
    AssetKind, EvmAssetsDto, EvmDraft, EvmFeesDto, EvmPrepared, RpcInfoDto,
};
use wallet_core::service::solana::{
    SolAssetKind, SolAssetsDto, SolDraft, SolFeesDto, SolPrepared, SolRpcInfoDto,
};
use wallet_core::service::{WalletPreview, WalletService};
use wallet_core::solana::SolNetwork;
use wallet_core::WalletError;
use zeroize::Zeroizing;

use crate::theme;
use crate::widgets::{self, chip};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AuthScreen {
    Welcome,
    Create,
    Import,
    Unlock,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CreateStep {
    Phrase,
    Confirm,
    Password,
}

pub(crate) struct CreateFlow {
    pub word_count: usize,
    pub mnemonic: Zeroizing<String>,
    pub passphrase: Zeroizing<String>,
    pub step: CreateStep,
    pub confirm_positions: [usize; 3],
    /// True once the three backup-check words were verified. Going back from
    /// the password step can then return to the confirm step without forcing
    /// the user to re-type words that were wiped from the inputs.
    pub confirmed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Btc,
    Evm,
    Solana,
    History,
    Settings,
}

pub(crate) struct AddTokenState {
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Clone)]
pub(crate) struct Notice {
    pub text: SharedString,
    pub is_error: bool,
}

pub(crate) enum SendMode {
    Btc {
        kind: BtcAddressType,
    },
    Evm {
        chain: EvmChain,
        asset: AssetKind,
        symbol: String,
    },
    Sol {
        network: SolNetwork,
        asset: SolAssetKind,
        symbol: String,
    },
}

pub(crate) struct SendOutcome {
    pub txid: String,
    pub explorer_url: String,
    /// `(label, value)` rows. Labels are Chinese i18n keys translated at render
    /// time so the result card follows a language switch.
    pub lines: Vec<(String, String)>,
    /// Show the "actual usage depends on on-chain gas" note (EVM sends).
    pub fee_note: bool,
}

pub(crate) struct SendState {
    pub mode: SendMode,
    pub busy: bool,
    pub error: Option<String>,
    pub btc_draft: Option<BtcDraft>,
    pub evm_draft: Option<EvmDraft>,
    pub sol_draft: Option<SolDraft>,
    /// Signed transaction retained between retries so a retry resends the same bytes.
    pub btc_prepared: Option<BtcPrepared>,
    pub evm_prepared: Option<EvmPrepared>,
    pub sol_prepared: Option<SolPrepared>,
    pub outcome: Option<SendOutcome>,
    pub busy_label: String,
}

pub struct WalletApp {
    pub(crate) service: WalletService,

    // Shared inputs
    pub(crate) passphrase_input: Entity<InputState>,
    pub(crate) confirm_inputs: [Entity<InputState>; 3],
    pub(crate) create_pw_input: Entity<InputState>,
    pub(crate) create_pw2_input: Entity<InputState>,
    pub(crate) phrase_input: Entity<InputState>,
    pub(crate) import_passphrase_input: Entity<InputState>,
    pub(crate) import_pw_input: Entity<InputState>,
    pub(crate) import_pw2_input: Entity<InputState>,
    pub(crate) unlock_pw_input: Entity<InputState>,
    pub(crate) send_to_input: Entity<InputState>,
    pub(crate) send_amount_input: Entity<InputState>,
    pub(crate) send_fee_input: Entity<InputState>,
    pub(crate) token_address_input: Entity<InputState>,
    pub(crate) token_symbol_input: Entity<InputState>,
    pub(crate) sol_token_mint_input: Entity<InputState>,
    pub(crate) sol_token_symbol_input: Entity<InputState>,
    pub(crate) custom_rpc_input: Entity<InputState>,
    pub(crate) sol_rpc_input: Entity<InputState>,

    // Auth state
    pub(crate) auth_screen: AuthScreen,
    pub(crate) create_word_count: usize,
    pub(crate) create_flow: Option<CreateFlow>,
    pub(crate) import_preview: Option<WalletPreview>,
    pub(crate) auth_busy: bool,
    pub(crate) auth_error: Option<String>,
    pub(crate) reset_confirm: bool,

    // Navigation
    pub(crate) tab: Tab,

    // BTC panel
    pub(crate) btc_network: BtcNetwork,
    pub(crate) btc_accounts: Vec<BtcAccountDto>,
    pub(crate) btc_kind: BtcAddressType,
    pub(crate) btc_balances: Option<Vec<BtcAddressBalanceDto>>,
    pub(crate) btc_balances_err: Option<String>,
    pub(crate) btc_loading: bool,
    pub(crate) btc_fees: Option<BtcFeesDto>,
    pub(crate) btc_fees_err: Option<String>,
    pub(crate) btc_fee_choice: usize,
    pub(crate) btc_seq: u64,
    pub(crate) btc_fees_seq: u64,

    // EVM panel
    pub(crate) evm_chain: EvmChain,
    pub(crate) evm_assets: Option<EvmAssetsDto>,
    pub(crate) evm_err: Option<String>,
    pub(crate) evm_loading: bool,
    pub(crate) evm_seq: u64,
    pub(crate) evm_fees: Option<EvmFeesDto>,
    pub(crate) evm_fees_err: Option<String>,
    pub(crate) evm_fee_choice: usize,
    pub(crate) evm_fees_seq: u64,
    /// Cached public EVM address of the unlocked wallet (set on unlock).
    pub(crate) evm_address: Option<String>,
    pub(crate) add_token: Option<AddTokenState>,
    pub(crate) add_token_seq: u64,

    // Solana panel
    pub(crate) sol_network: SolNetwork,
    pub(crate) sol_assets: Option<SolAssetsDto>,
    pub(crate) sol_err: Option<String>,
    pub(crate) sol_loading: bool,
    pub(crate) sol_seq: u64,
    pub(crate) sol_fees: Option<SolFeesDto>,
    pub(crate) sol_fees_err: Option<String>,
    pub(crate) sol_fee_choice: usize,
    pub(crate) sol_fees_seq: u64,
    /// Cached public Solana address of the unlocked wallet (set on unlock).
    pub(crate) sol_address: Option<String>,
    pub(crate) add_sol_token: Option<AddTokenState>,
    pub(crate) add_sol_token_seq: u64,

    // Solana settings
    /// Network selected on the Settings page (independent from the Solana panel).
    pub(crate) settings_sol_network: SolNetwork,
    pub(crate) sol_rpc_info: Option<SolRpcInfoDto>,
    pub(crate) sol_probes: Option<Vec<ProbedRpc>>,
    pub(crate) sol_rpc_busy: bool,
    pub(crate) sol_rpc_err: Option<String>,
    pub(crate) sol_rpc_seq: u64,

    // History
    pub(crate) history: Vec<SendRecord>,
    pub(crate) history_loading: bool,
    pub(crate) history_filter: Option<ChainKind>,
    pub(crate) history_seq: u64,

    // Settings
    pub(crate) settings_chain: EvmChain,
    pub(crate) rpc_info: Option<RpcInfoDto>,
    pub(crate) rpc_probes: Option<Vec<ProbedRpc>>,
    pub(crate) rpc_busy: bool,
    pub(crate) rpc_err: Option<String>,
    pub(crate) rpc_seq: u64,

    // Send overlay
    pub(crate) send: Option<SendState>,
    pub(crate) send_seq: u64,

    // Transient toast
    pub(crate) notice: Option<Notice>,
    pub(crate) notice_seq: u64,

    _subscriptions: Vec<Subscription>,
}

impl WalletApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let service = WalletService::new().unwrap_or_else(|platform_error| {
            // Fall back to a local directory if platform dirs are unavailable.
            let local_dir = std::env::current_dir()
                .unwrap_or_default()
                .join("gpwallet-data");
            eprintln!(
                "{}",
                tf(
                    "无法定位应用数据目录（{}），改用 {}",
                    &[
                        &platform_error.to_string(),
                        &local_dir.display().to_string()
                    ]
                )
            );
            WalletService::with_data_dir(local_dir).unwrap_or_else(|local_error| {
                let temp_dir = std::env::temp_dir().join("gpwallet-data");
                eprintln!(
                    "{}",
                    tf(
                        "无法在当前目录初始化数据目录（{}），改用 {}",
                        &[&local_error.to_string(), &temp_dir.display().to_string()]
                    )
                );
                // Last resort: without a core runtime the app cannot function.
                WalletService::with_data_dir(temp_dir)
                    .unwrap_or_else(|_| panic!("{}", t("初始化钱包服务失败：无法创建异步运行时")))
            })
        });

        let mut make_input = |placeholder: &'static str, masked: bool, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let state = InputState::new(window, cx).placeholder(placeholder);
                if masked {
                    state.masked(true)
                } else {
                    state
                }
            })
        };

        let passphrase_input = make_input(
            t("可选：BIP39 passphrase（第 25 词），留空则使用标准助记词"),
            true,
            cx,
        );
        let confirm_inputs = [
            make_input(t("输入单词"), false, cx),
            make_input(t("输入单词"), false, cx),
            make_input(t("输入单词"), false, cx),
        ];
        let create_pw_input = make_input(t("设置本地解锁密码（至少 8 位）"), true, cx);
        let create_pw2_input = make_input(t("再次输入密码"), true, cx);
        let phrase_input = make_input(t("输入 12 或 24 个英文助记词，以空格分隔"), false, cx);
        let import_passphrase_input = make_input(t("可选：BIP39 passphrase（第 25 词）"), true, cx);
        let import_pw_input = make_input(t("设置本地解锁密码（至少 8 位）"), true, cx);
        let import_pw2_input = make_input(t("再次输入密码"), true, cx);
        let unlock_pw_input = make_input(t("输入密码解锁钱包"), true, cx);
        let send_to_input = make_input(t("收款地址"), false, cx);
        let send_amount_input = make_input(t("金额"), false, cx);
        let send_fee_input = make_input(t("自定义费率 (sat/vB)"), false, cx);
        let token_address_input =
            make_input(t("ERC-20 合约地址（0x 开头的 40 位十六进制）"), false, cx);
        let token_symbol_input = make_input(
            t("可选：代币符号（合约 symbol() 不可用时手动填写）"),
            false,
            cx,
        );
        let sol_token_mint_input = make_input(t("SPL 代币铸造地址（base58）"), false, cx);
        let sol_token_symbol_input =
            make_input(t("可选：代币符号（铸造账户无元数据时手动填写）"), false, cx);
        let custom_rpc_input = make_input(t("自定义 RPC 地址（https://...）"), false, cx);
        let sol_rpc_input = make_input(t("Solana 自定义 RPC 地址（https://...）"), false, cx);

        // Enter submits the active form, matching the unlock screen's behaviour.
        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe_in(
            &unlock_pw_input,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_unlock(window, cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &create_pw2_input,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.create_submit(window, cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &import_pw2_input,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.import_submit(window, cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &token_address_input,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_add_token(window, cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &token_symbol_input,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_add_token(window, cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &sol_token_mint_input,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_add_sol_token(window, cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &sol_token_symbol_input,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_add_sol_token(window, cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &custom_rpc_input,
            window,
            |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.settings_set_custom_rpc(cx);
                }
            },
        ));
        subscriptions.push(cx.subscribe_in(
            &sol_rpc_input,
            window,
            |this, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.sol_settings_set_custom_rpc(cx);
                }
            },
        ));

        let has_wallet = service.has_wallet();
        let btc_network = service.selected_btc_network();
        let evm_chain = service.selected_evm_chain();
        let sol_network = service.selected_sol_network();
        let mut app = Self {
            service,
            passphrase_input,
            confirm_inputs,
            create_pw_input,
            create_pw2_input,
            phrase_input,
            import_passphrase_input,
            import_pw_input,
            import_pw2_input,
            unlock_pw_input,
            send_to_input,
            send_amount_input,
            send_fee_input,
            token_address_input,
            token_symbol_input,
            sol_token_mint_input,
            sol_token_symbol_input,
            custom_rpc_input,
            sol_rpc_input,
            auth_screen: if has_wallet {
                AuthScreen::Unlock
            } else {
                AuthScreen::Welcome
            },
            create_word_count: 12,
            create_flow: None,
            import_preview: None,
            auth_busy: false,
            auth_error: None,
            reset_confirm: false,
            tab: Tab::Btc,
            btc_network,
            btc_accounts: Vec::new(),
            btc_kind: BtcAddressType::P2wpkh,
            btc_balances: None,
            btc_balances_err: None,
            btc_loading: false,
            btc_fees: None,
            btc_fees_err: None,
            btc_fee_choice: 1,
            btc_seq: 0,
            btc_fees_seq: 0,
            evm_chain,
            evm_assets: None,
            evm_err: None,
            evm_loading: false,
            evm_seq: 0,
            evm_fees: None,
            evm_fees_err: None,
            evm_fee_choice: 1,
            evm_fees_seq: 0,
            evm_address: None,
            add_token: None,
            add_token_seq: 0,
            sol_network,
            sol_assets: None,
            sol_err: None,
            sol_loading: false,
            sol_seq: 0,
            sol_fees: None,
            sol_fees_err: None,
            sol_fee_choice: 1,
            sol_fees_seq: 0,
            sol_address: None,
            add_sol_token: None,
            add_sol_token_seq: 0,
            settings_sol_network: sol_network,
            sol_rpc_info: None,
            sol_probes: None,
            sol_rpc_busy: false,
            sol_rpc_err: None,
            sol_rpc_seq: 0,
            history: Vec::new(),
            history_loading: false,
            history_filter: None,
            history_seq: 0,
            settings_chain: evm_chain,
            rpc_info: None,
            rpc_probes: None,
            rpc_busy: false,
            rpc_err: None,
            rpc_seq: 0,
            send: None,
            send_seq: 0,
            notice: None,
            notice_seq: 0,
            _subscriptions: subscriptions,
        };
        app.start_poll(cx);
        app
    }

    // -----------------------------------------------------------------
    // Common helpers
    // -----------------------------------------------------------------

    pub(crate) fn notify_toast(
        &mut self,
        text: impl Into<SharedString>,
        is_error: bool,
        cx: &mut Context<Self>,
    ) {
        self.notice_seq += 1;
        let seq = self.notice_seq;
        self.notice = Some(Notice {
            text: text.into(),
            is_error,
        });
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(3200))
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.notice_seq == seq {
                    this.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn copy(&mut self, text: &str, label: &str, cx: &mut Context<Self>) {
        widgets::copy_text(cx, text);
        self.notify_toast(tf("已复制{}", &[label]), false, cx);
    }

    /// Copy a secret (mnemonic / passphrase) and clear the clipboard after 30s
    /// if it still holds the same text.
    pub(crate) fn copy_sensitive(&mut self, text: &str, label: &str, cx: &mut Context<Self>) {
        widgets::copy_text(cx, text);
        self.notify_toast(tf("已复制{}，30 秒后将自动清空剪贴板", &[label]), true, cx);
        // Keep the expected secret zeroized while the 30s cleanup timer runs.
        let expected = Zeroizing::new(text.to_string());
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(30))
                .await;
            let _ = this.update(cx, |_, cx| {
                let still_same = cx
                    .read_from_clipboard()
                    .and_then(|item| item.text())
                    .map(|t| t == expected.as_str())
                    .unwrap_or(false);
                if still_same {
                    cx.write_to_clipboard(ClipboardItem::new_string(String::new()));
                }
            });
        })
        .detach();
    }

    /// Switch the UI language at runtime, persist it and refresh input placeholders.
    pub(crate) fn set_language(&mut self, lang: Lang, window: &mut Window, cx: &mut Context<Self>) {
        if i18n::current() == lang {
            return;
        }
        self.service.set_language(lang);
        i18n::set(lang);
        self.update_placeholders(window, cx);
        // Error strings are translated when created; drop stale ones in the old language.
        self.auth_error = None;
        self.notice = None;
        self.btc_balances_err = None;
        self.btc_fees_err = None;
        self.evm_err = None;
        self.evm_fees_err = None;
        self.sol_err = None;
        self.sol_fees_err = None;
        self.rpc_err = None;
        self.sol_rpc_err = None;
        if let Some(send) = &mut self.send {
            send.error = None;
            // An in-flight operation gets the generic busy label in the new language.
            send.busy_label.clear();
        }
        if let Some(add) = &mut self.add_token {
            add.error = None;
        }
        if let Some(add) = &mut self.add_sol_token {
            add.error = None;
        }
        if let Some(dto) = &mut self.evm_assets {
            for asset in &mut dto.assets {
                asset.error = None;
            }
        }
        if let Some(dto) = &mut self.sol_assets {
            for asset in &mut dto.assets {
                asset.error = None;
            }
        }
        cx.notify();
    }

    fn update_placeholders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let placeholders: Vec<(&Entity<InputState>, &'static str)> = vec![
            (
                &self.passphrase_input,
                t("可选：BIP39 passphrase（第 25 词），留空则使用标准助记词"),
            ),
            (&self.confirm_inputs[0], t("输入单词")),
            (&self.confirm_inputs[1], t("输入单词")),
            (&self.confirm_inputs[2], t("输入单词")),
            (&self.create_pw_input, t("设置本地解锁密码（至少 8 位）")),
            (&self.create_pw2_input, t("再次输入密码")),
            (
                &self.phrase_input,
                t("输入 12 或 24 个英文助记词，以空格分隔"),
            ),
            (
                &self.import_passphrase_input,
                t("可选：BIP39 passphrase（第 25 词）"),
            ),
            (&self.import_pw_input, t("设置本地解锁密码（至少 8 位）")),
            (&self.import_pw2_input, t("再次输入密码")),
            (&self.unlock_pw_input, t("输入密码解锁钱包")),
            (&self.send_to_input, t("收款地址")),
            (&self.send_amount_input, t("金额")),
            (&self.send_fee_input, t("自定义费率 (sat/vB)")),
            (
                &self.token_address_input,
                t("ERC-20 合约地址（0x 开头的 40 位十六进制）"),
            ),
            (
                &self.token_symbol_input,
                t("可选：代币符号（合约 symbol() 不可用时手动填写）"),
            ),
            (&self.sol_token_mint_input, t("SPL 代币铸造地址（base58）")),
            (
                &self.sol_token_symbol_input,
                t("可选：代币符号（铸造账户无元数据时手动填写）"),
            ),
            (&self.custom_rpc_input, t("自定义 RPC 地址（https://...）")),
            (
                &self.sol_rpc_input,
                t("Solana 自定义 RPC 地址（https://...）"),
            ),
        ];
        for (input, text) in placeholders {
            input.update(cx, |state, cx| state.set_placeholder(text, window, cx));
        }
    }

    fn render_lang_switch(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let current = i18n::current();
        div()
            .id("lang-switch")
            .absolute()
            .top(px(18.))
            .right(px(18.))
            .flex()
            .flex_row()
            .gap_2()
            .child(
                chip(
                    "lang-zh",
                    Lang::Zh.native_name(),
                    current == Lang::Zh,
                    theme::ACCENT,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.set_language(Lang::Zh, window, cx)
                })),
            )
            .child(
                chip(
                    "lang-en",
                    Lang::En.native_name(),
                    current == Lang::En,
                    theme::ACCENT,
                )
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.set_language(Lang::En, window, cx)
                })),
            )
    }

    pub(crate) fn read_input(&self, input: &Entity<InputState>, cx: &App) -> String {
        input.read(cx).value().to_string()
    }

    pub(crate) fn clear_input(
        &self,
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut App,
    ) {
        input.update(cx, |state, cx| state.set_value("", window, cx));
    }

    /// Clear every input that may hold key material or a password.
    pub(crate) fn clear_auth_inputs(&self, window: &mut Window, cx: &mut App) {
        self.clear_input(&self.passphrase_input, window, cx);
        self.clear_input(&self.phrase_input, window, cx);
        self.clear_input(&self.import_passphrase_input, window, cx);
        self.clear_input(&self.create_pw_input, window, cx);
        self.clear_input(&self.create_pw2_input, window, cx);
        self.clear_input(&self.import_pw_input, window, cx);
        self.clear_input(&self.import_pw2_input, window, cx);
        self.clear_input(&self.unlock_pw_input, window, cx);
        for input in &self.confirm_inputs {
            self.clear_input(input, window, cx);
        }
    }

    /// Called after create/unlock succeeded: load BTC accounts and start refreshing.
    pub(crate) fn enter_main(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_auth_inputs(window, cx);
        self.auth_screen = AuthScreen::Unlock;
        self.create_flow = None;
        self.import_preview = None;
        self.auth_error = None;
        self.auth_busy = false;
        self.reset_confirm = false;
        self.tab = Tab::Btc;
        self.evm_address = self.service.current_evm_address();
        self.sol_address = self.service.current_sol_address();
        self.load_btc_accounts(cx);
        self.btc_balances = None;
        self.btc_balances_err = None;
        self.evm_assets = None;
        self.evm_err = None;
        self.sol_assets = None;
        self.sol_err = None;
        self.sol_fees = None;
        self.sol_fees_err = None;
        self.add_sol_token = None;
        self.history = self.service.history();
        self.history_filter = None;
        self.settings_chain = self.evm_chain;
        self.rpc_info = Some(self.service.evm_rpc_info(self.settings_chain));
        self.settings_sol_network = self.sol_network;
        self.sol_rpc_info = Some(self.service.sol_rpc_info(self.sol_network));
        self.refresh_btc(cx);
        if self.history.iter().any(|r| r.needs_refresh()) {
            self.refresh_history(cx);
        }
        cx.notify();
    }

    pub(crate) fn load_btc_accounts(&mut self, cx: &mut Context<Self>) {
        match self.service.btc_accounts(self.btc_network) {
            Ok(accounts) => {
                self.btc_accounts = accounts;
                if !self.btc_accounts.iter().any(|a| a.kind == self.btc_kind) {
                    self.btc_kind = BtcAddressType::P2wpkh;
                }
            }
            Err(e) => {
                self.btc_accounts.clear();
                self.notify_toast(e.to_string(), true, cx);
            }
        }
    }

    pub(crate) fn lock_wallet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.service.lock();
        // Invalidate any in-flight async responses from the previous session.
        self.btc_seq += 1;
        self.btc_fees_seq += 1;
        self.evm_seq += 1;
        self.evm_fees_seq += 1;
        self.rpc_seq += 1;
        self.send_seq += 1;
        self.history_seq += 1;
        self.add_token_seq += 1;
        self.sol_seq += 1;
        self.sol_fees_seq += 1;
        self.sol_rpc_seq += 1;
        self.add_sol_token_seq += 1;
        self.sol_address = None;
        self.evm_address = None;
        self.create_flow = None;
        self.import_preview = None;
        self.btc_balances = None;
        self.btc_accounts.clear();
        self.evm_assets = None;
        self.evm_fees = None;
        self.evm_fees_err = None;
        self.sol_assets = None;
        self.sol_fees = None;
        self.sol_fees_err = None;
        self.sol_err = None;
        self.sol_loading = false;
        self.add_sol_token = None;
        self.sol_rpc_info = None;
        self.sol_probes = None;
        self.sol_rpc_busy = false;
        self.sol_rpc_err = None;
        self.settings_sol_network = self.sol_network;
        self.add_token = None;
        self.send = None;
        self.rpc_info = None;
        self.rpc_probes = None;
        self.auth_error = None;
        self.auth_busy = false;
        self.reset_confirm = false;
        self.auth_screen = AuthScreen::Unlock;
        self.clear_auth_inputs(window, cx);
        self.clear_input(&self.send_to_input, window, cx);
        self.clear_input(&self.send_amount_input, window, cx);
        self.clear_input(&self.send_fee_input, window, cx);
        self.clear_input(&self.token_address_input, window, cx);
        self.clear_input(&self.token_symbol_input, window, cx);
        cx.notify();
    }

    // -----------------------------------------------------------------
    // Async refresh tasks
    // -----------------------------------------------------------------

    pub(crate) fn refresh_btc(&mut self, cx: &mut Context<Self>) {
        self.refresh_btc_balances(cx);
        self.refresh_btc_fees(cx);
    }

    pub(crate) fn refresh_btc_balances(&mut self, cx: &mut Context<Self>) {
        if !self.service.is_unlocked() {
            return;
        }
        let net = self.btc_network;
        self.btc_seq += 1;
        let seq = self.btc_seq;
        self.btc_loading = true;
        self.btc_balances_err = None;
        let task = self.service.btc_balances(net);
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err(WalletError::other(t("后台任务已取消"))));
            let _ = this.update(cx, |this, cx| {
                if this.btc_seq != seq {
                    return;
                }
                this.btc_loading = false;
                match result {
                    Ok(list) => {
                        this.btc_balances = Some(list);
                        this.btc_balances_err = None;
                    }
                    Err(e) => {
                        this.btc_balances_err = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn refresh_btc_fees(&mut self, cx: &mut Context<Self>) {
        if !self.service.is_unlocked() {
            return;
        }
        let net = self.btc_network;
        self.btc_fees_seq += 1;
        let seq = self.btc_fees_seq;
        let task = self.service.btc_fees(net);
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err(WalletError::other(t("后台任务已取消"))));
            let _ = this.update(cx, |this, cx| {
                if this.btc_fees_seq != seq {
                    return;
                }
                match result {
                    Ok(f) => {
                        this.btc_fees = Some(f);
                        this.btc_fees_err = None;
                    }
                    Err(e) => {
                        this.btc_fees_err = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn refresh_evm_fees(&mut self, cx: &mut Context<Self>) {
        if !self.service.is_unlocked() {
            return;
        }
        let chain = self.evm_chain;
        self.evm_fees_seq += 1;
        let seq = self.evm_fees_seq;
        let task = self.service.evm_fees(chain);
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err(WalletError::other(t("后台任务已取消"))));
            let _ = this.update(cx, |this, cx| {
                if this.evm_fees_seq != seq || this.evm_chain != chain {
                    return;
                }
                match result {
                    Ok(fees) => {
                        this.evm_fees = Some(fees);
                        this.evm_fees_err = None;
                    }
                    Err(e) => {
                        this.evm_fees_err = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn refresh_evm(&mut self, cx: &mut Context<Self>) {
        if !self.service.is_unlocked() {
            return;
        }
        let chain = self.evm_chain;
        self.evm_seq += 1;
        let seq = self.evm_seq;
        self.evm_loading = true;
        self.evm_err = None;
        let task = self.service.evm_refresh_assets(chain);
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err(WalletError::other(t("后台任务已取消"))));
            let _ = this.update(cx, |this, cx| {
                if this.evm_seq != seq {
                    return;
                }
                this.evm_loading = false;
                match result {
                    Ok(dto) => {
                        this.evm_assets = Some(dto);
                        this.evm_err = None;
                    }
                    Err(e) => {
                        this.evm_err = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn refresh_sol_fees(&mut self, cx: &mut Context<Self>) {
        if !self.service.is_unlocked() {
            return;
        }
        let network = self.sol_network;
        self.sol_fees_seq += 1;
        let seq = self.sol_fees_seq;
        let task = self.service.sol_fees(network);
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err(WalletError::other(t("后台任务已取消"))));
            let _ = this.update(cx, |this, cx| {
                if this.sol_fees_seq != seq || this.sol_network != network {
                    return;
                }
                match result {
                    Ok(fees) => {
                        this.sol_fees = Some(fees);
                        this.sol_fees_err = None;
                    }
                    Err(e) => {
                        this.sol_fees_err = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Polling entry point: skips a tick while a refresh is still in flight, so
    /// a slow RPC cannot accumulate overlapping requests. Manual refreshes call
    /// `refresh_sol` directly and supersede any in-flight one via the sequence.
    pub(crate) fn poll_sol(&mut self, cx: &mut Context<Self>) {
        if self.sol_loading {
            return;
        }
        self.refresh_sol(cx);
    }

    pub(crate) fn refresh_sol(&mut self, cx: &mut Context<Self>) {
        if !self.service.is_unlocked() {
            return;
        }
        let network = self.sol_network;
        self.sol_seq += 1;
        let seq = self.sol_seq;
        self.sol_loading = true;
        self.sol_err = None;
        let task = self.service.sol_refresh_assets(network);
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err(WalletError::other(t("后台任务已取消"))));
            let _ = this.update(cx, |this, cx| {
                if this.sol_seq != seq || this.sol_network != network {
                    return;
                }
                this.sol_loading = false;
                match result {
                    Ok(dto) => {
                        this.sol_assets = Some(dto);
                        this.sol_err = None;
                    }
                    Err(e) => {
                        this.sol_err = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Switch the Solana cluster, resetting cached balances/fees and loading the
    /// new network's assets.
    pub(crate) fn set_sol_network(&mut self, network: SolNetwork, cx: &mut Context<Self>) {
        if self.sol_network == network {
            return;
        }
        self.service.set_selected_sol_network(network);
        self.sol_network = network;
        self.sol_assets = None;
        self.sol_err = None;
        self.sol_fees = None;
        self.sol_fees_err = None;
        self.sol_fees_seq += 1;
        self.sol_seq += 1;
        self.refresh_sol(cx);
        cx.notify();
    }

    pub(crate) fn refresh_history(&mut self, cx: &mut Context<Self>) {
        if !self.service.is_unlocked() {
            return;
        }
        self.history_seq += 1;
        let seq = self.history_seq;
        self.history_loading = true;
        let task = self.service.refresh_history();
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err(WalletError::other(t("后台任务已取消"))));
            let _ = this.update(cx, |this, cx| {
                if this.history_seq != seq {
                    return;
                }
                this.history_loading = false;
                match result {
                    Ok(list) => this.history = list,
                    Err(_) => this.history = this.service.history(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_poll(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_secs(20))
                .await;
            let alive = this
                .update(cx, |this, cx| {
                    if !this.service.is_unlocked() || this.auth_busy {
                        return;
                    }
                    if this.send.is_some()
                        || this.add_token.is_some()
                        || this.add_sol_token.is_some()
                    {
                        return;
                    }
                    match this.tab {
                        Tab::Btc => this.refresh_btc(cx),
                        Tab::Evm => this.refresh_evm(cx),
                        Tab::Solana => this.poll_sol(cx),
                        Tab::History => {
                            if this.history.iter().any(|r| r.needs_refresh()) {
                                this.refresh_history(cx);
                            }
                        }
                        Tab::Settings => {}
                    }
                    // Avoid refreshing history twice when already on the History
                    // tab, and skip it entirely when nothing is still tracked.
                    let history_due = this.history.iter().any(|r| r.needs_refresh());
                    if history_due && this.tab != Tab::History {
                        this.refresh_history(cx);
                    }
                })
                .is_ok();
            if !alive {
                break;
            }
        })
        .detach();
    }

    /// Global keyboard shortcut handling (Escape closes overlays when not busy).
    pub(crate) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.is_held {
            return;
        }
        let m = &event.keystroke.modifiers;
        if m.control || m.alt || m.platform {
            return;
        }
        let key = event.keystroke.key.as_str();
        if key == "enter" {
            // Enter in one of the send form's text inputs advances to the
            // preview step (never broadcasts). Focused buttons handle
            // Enter/Space themselves via GPUI keyboard activation, so only
            // intercept Enter when focus is inside one of these inputs.
            let on_send_input = self.send.is_some()
                && [
                    &self.send_to_input,
                    &self.send_amount_input,
                    &self.send_fee_input,
                ]
                .iter()
                .any(|input| input.read(cx).focus_handle(cx).is_focused(window));
            if on_send_input {
                if let Some(s) = &self.send {
                    if !s.busy
                        && s.outcome.is_none()
                        && s.btc_draft.is_none()
                        && s.evm_draft.is_none()
                        && s.sol_draft.is_none()
                    {
                        self.send_preview_click(cx);
                        cx.stop_propagation();
                    }
                }
            }
            return;
        }
        if key != "escape" {
            return;
        }
        if let Some(add) = &self.add_sol_token {
            if add.busy {
                return;
            }
            self.close_add_sol_token(cx);
            cx.stop_propagation();
        } else if let Some(add) = &self.add_token {
            if add.busy {
                return;
            }
            self.close_add_token(cx);
            cx.stop_propagation();
        } else if self.send.is_some() {
            if self.send.as_ref().map(|s| s.busy).unwrap_or(false) {
                return;
            }
            self.close_send(window, cx);
            cx.stop_propagation();
        }
    }

    fn render_notice(&self, notice: &Notice) -> impl IntoElement {
        let (bg, border, fg) = if notice.is_error {
            (theme::DANGER_SOFT, theme::DANGER_BORDER, theme::DANGER_TEXT)
        } else {
            (theme::GREEN_SOFT, theme::GREEN_BORDER, theme::GREEN_TEXT)
        };
        div()
            .absolute()
            .bottom(px(22.))
            .right(px(22.))
            .px(px(16.))
            .py(px(10.))
            .rounded(px(8.))
            .bg(rgb(bg))
            .border_1()
            .border_color(rgb(border))
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(fg))
            .shadow_lg()
            .child(notice.text.clone())
    }
}

impl Render for WalletApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body: AnyElement = if self.service.is_unlocked() {
            self.render_main(window, cx)
        } else {
            match self.auth_screen {
                AuthScreen::Welcome => self.render_welcome(window, cx),
                AuthScreen::Create => self.render_create(window, cx),
                AuthScreen::Import => self.render_import(window, cx),
                AuthScreen::Unlock => self.render_unlock(window, cx),
            }
        };

        let mut root = div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(theme::BG))
            .text_color(rgb(theme::TEXT))
            .font_family(theme::FONT)
            .text_sm()
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(body);
        if !self.service.is_unlocked() {
            root = root.child(self.render_lang_switch(cx));
        }
        if let Some(notice) = &self.notice {
            root = root.child(self.render_notice(notice));
        }
        root
    }
}

/// App entry: initialize GPUI kit, apply the dark theme, open the main window.
pub fn run() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            Theme::change(ThemeMode::Dark, None, cx);
            // Keep the vertical scrollbar visible whenever content overflows
            // instead of relying on the OS auto-hide convention.
            Theme::set_scrollbar_mode(ScrollbarMode::Always, cx);
            let bounds = Bounds::centered(None, size(px(1220.), px(800.)), cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(1020.), px(700.))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| WalletApp::new(window, cx)),
            )
            .detach_and_log_err(cx);
        });
}
