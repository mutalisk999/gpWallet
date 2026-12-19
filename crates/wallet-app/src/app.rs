//! Root application entity: state, async task wiring and screen shell.

use std::time::Duration;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use wallet_core::btc::BtcNetwork;
use wallet_core::evm::chainlist::ProbedRpc;
use wallet_core::evm::EvmChain;
use wallet_core::hd::BtcAddressType;
use wallet_core::history::{ChainKind, SendRecord};
use wallet_core::service::btc::{BtcAccountDto, BtcAddressBalanceDto, BtcDraft, BtcFeesDto};
use wallet_core::service::evm::{AssetKind, EvmAssetsDto, EvmDraft, RpcInfoDto};
use wallet_core::service::{WalletPreview, WalletService};
use wallet_core::WalletError;
use zeroize::Zeroizing;

use crate::theme;
use crate::widgets;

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
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tab {
    Btc,
    Evm,
    History,
    Settings,
}

pub(crate) struct AddTokenState {
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Clone)]
pub(crate) struct Notice {
    pub text: String,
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
}

pub(crate) struct SendOutcome {
    pub txid: String,
    pub explorer_url: String,
    pub lines: Vec<(String, String)>,
}

pub(crate) struct SendState {
    pub mode: SendMode,
    pub busy: bool,
    pub error: Option<String>,
    pub btc_draft: Option<BtcDraft>,
    pub evm_draft: Option<EvmDraft>,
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
    pub(crate) custom_rpc_input: Entity<InputState>,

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

    // EVM panel
    pub(crate) evm_chain: EvmChain,
    pub(crate) evm_assets: Option<EvmAssetsDto>,
    pub(crate) evm_err: Option<String>,
    pub(crate) evm_loading: bool,
    pub(crate) evm_seq: u64,
    pub(crate) add_token: Option<AddTokenState>,

    // History
    pub(crate) history: Vec<SendRecord>,
    pub(crate) history_loading: bool,
    pub(crate) history_filter: Option<ChainKind>,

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
        let service = WalletService::new().unwrap_or_else(|e| {
            // Fall back to a local directory if platform dirs are unavailable.
            let dir = std::env::current_dir()
                .unwrap_or_default()
                .join("gpwallet-data");
            eprintln!("无法定位应用数据目录（{e}），改用 {}", dir.display());
            WalletService::with_data_dir(dir).expect("初始化钱包服务失败")
        });

        let mut mk = |placeholder: &'static str, masked: bool, cx: &mut Context<Self>| {
            cx.new(|cx| {
                let state = InputState::new(window, cx).placeholder(placeholder);
                if masked {
                    state.masked(true)
                } else {
                    state
                }
            })
        };

        let passphrase_input = mk(
            "可选：BIP39 passphrase（第 25 词），留空则使用标准助记词",
            true,
            cx,
        );
        let confirm_inputs = [
            mk("输入单词", false, cx),
            mk("输入单词", false, cx),
            mk("输入单词", false, cx),
        ];
        let create_pw_input = mk("设置本地解锁密码（至少 8 位）", true, cx);
        let create_pw2_input = mk("再次输入密码", true, cx);
        let phrase_input = mk("输入 12 或 24 个英文助记词，以空格分隔", false, cx);
        let import_passphrase_input = mk("可选：BIP39 passphrase（第 25 词）", true, cx);
        let import_pw_input = mk("设置本地解锁密码（至少 8 位）", true, cx);
        let import_pw2_input = mk("再次输入密码", true, cx);
        let unlock_pw_input = mk("输入密码解锁钱包", true, cx);
        let send_to_input = mk("收款地址", false, cx);
        let send_amount_input = mk("金额", false, cx);
        let send_fee_input = mk("自定义费率 (sat/vB)", false, cx);
        let token_address_input = mk("ERC-20 合约地址（0x 开头的 40 位十六进制）", false, cx);
        let token_symbol_input = mk(
            "可选：代币符号（合约 symbol() 不可用时手动填写）",
            false,
            cx,
        );
        let custom_rpc_input = mk("自定义 RPC 地址（https://...）", false, cx);

        let subs = vec![cx.subscribe_in(
            &unlock_pw_input,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_unlock(window, cx);
                }
            },
        )];

        let has_wallet = service.has_wallet();
        let btc_network = service.selected_btc_network();
        let evm_chain = service.selected_evm_chain();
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
            custom_rpc_input,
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
            evm_chain,
            evm_assets: None,
            evm_err: None,
            evm_loading: false,
            evm_seq: 0,
            add_token: None,
            history: Vec::new(),
            history_loading: false,
            history_filter: None,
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
            _subscriptions: subs,
        };
        app.start_poll(cx);
        app
    }

    // -----------------------------------------------------------------
    // Common helpers
    // -----------------------------------------------------------------

    pub(crate) fn notify_toast(
        &mut self,
        text: impl Into<String>,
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
        self.notify_toast(format!("已复制{label}"), false, cx);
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

    /// Called after create/unlock succeeded: load BTC accounts and start refreshing.
    pub(crate) fn enter_main(&mut self, cx: &mut Context<Self>) {
        self.auth_screen = AuthScreen::Unlock;
        self.create_flow = None;
        self.import_preview = None;
        self.auth_error = None;
        self.auth_busy = false;
        self.reset_confirm = false;
        self.tab = Tab::Btc;
        self.load_btc_accounts(cx);
        self.btc_balances = None;
        self.btc_balances_err = None;
        self.evm_assets = None;
        self.evm_err = None;
        self.history = self.service.history();
        self.history_filter = None;
        self.settings_chain = self.evm_chain;
        self.rpc_info = Some(self.service.evm_rpc_info(self.settings_chain));
        self.refresh_btc(cx);
        self.refresh_history(cx);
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
        self.evm_seq += 1;
        self.rpc_seq += 1;
        self.send_seq += 1;
        self.create_flow = None;
        self.import_preview = None;
        self.btc_balances = None;
        self.btc_accounts.clear();
        self.evm_assets = None;
        self.add_token = None;
        self.send = None;
        self.rpc_info = None;
        self.rpc_probes = None;
        self.auth_error = None;
        self.auth_busy = false;
        self.reset_confirm = false;
        self.auth_screen = AuthScreen::Unlock;
        self.clear_input(&self.unlock_pw_input, window, cx);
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
                .unwrap_or_else(|_| Err(WalletError::other("后台任务已取消")));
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
        let seq = self.btc_seq;
        let task = self.service.btc_fees(net);
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err(WalletError::other("后台任务已取消")));
            let _ = this.update(cx, |this, cx| {
                if this.btc_seq != seq {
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
                .unwrap_or_else(|_| Err(WalletError::other("后台任务已取消")));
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

    pub(crate) fn refresh_history(&mut self, cx: &mut Context<Self>) {
        if !self.service.is_unlocked() {
            return;
        }
        self.history_loading = true;
        let task = self.service.refresh_history();
        cx.spawn(async move |this, cx| {
            let result = task
                .await
                .unwrap_or_else(|_| Err(WalletError::other("后台任务已取消")));
            let _ = this.update(cx, |this, cx| {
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
                    if this.send.is_some() || this.add_token.is_some() {
                        return;
                    }
                    match this.tab {
                        Tab::Btc => this.refresh_btc(cx),
                        Tab::Evm => this.refresh_evm(cx),
                        Tab::History => this.refresh_history(cx),
                        Tab::Settings => {}
                    }
                    if this
                        .history
                        .iter()
                        .any(|r| r.status == wallet_core::history::TxStatus::Pending)
                    {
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

    fn render_notice(&self, notice: Notice) -> impl IntoElement {
        let (bg, border, fg) = if notice.is_error {
            (theme::DANGER_SOFT, 0x6e2b2b, 0xffb4ae)
        } else {
            (theme::GREEN_SOFT, 0x1f5a33, 0xb7f0c8)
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
            .text_color(rgb(fg))
            .shadow_lg()
            .child(notice.text)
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

        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(theme::BG))
            .text_color(rgb(theme::TEXT))
            .font_family(theme::FONT)
            .text_sm()
            .child(body)
            .when_some(self.notice.clone(), |d, n| d.child(self.render_notice(n)))
    }
}

/// App entry: initialize GPUI kit, apply the dark theme, open the main window.
pub fn run() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            Theme::change(ThemeMode::Dark, None, cx);
            let bounds = Bounds::centered(None, size(px(1180.), px(780.)), cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| WalletApp::new(window, cx)),
            )
            .detach_and_log_err(cx);
        });
}
