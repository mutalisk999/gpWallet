//! Read-only live network smoke tests. Run with:
//! `cargo test -p wallet-core --test live_smoke -- --ignored --nocapture`

use wallet_core::btc::BtcNetwork;
use wallet_core::evm::EvmChain;
use wallet_core::service::solana::SolAssetKind;
use wallet_core::service::WalletService;
use wallet_core::solana::SolNetwork;

const PHRASE: &str =
    "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

#[test]
#[ignore = "requires network access (mempool.space, chainlist.org, public RPCs)"]
fn live_readonly_smoke() {
    let dir = tempfile::tempdir().unwrap();
    let svc = WalletService::with_data_dir(dir.path().to_path_buf()).unwrap();
    futures::executor::block_on(svc.create_wallet(
        zeroize::Zeroizing::new(PHRASE.to_string()),
        zeroize::Zeroizing::new(String::new()),
        zeroize::Zeroizing::new("password123".to_string()),
    ))
    .unwrap()
    .unwrap();

    // --- BTC: recommended fees + UTXO listing on both networks ---
    for net in BtcNetwork::ALL {
        let fees = futures::executor::block_on(svc.btc_fees(net))
            .unwrap()
            .unwrap();
        assert!(fees.fastest >= 1 && fees.minimum >= 1);
        let balances = futures::executor::block_on(svc.btc_balances(net))
            .unwrap()
            .unwrap();
        assert_eq!(balances.len(), 4);
        println!("BTC {} fees: fastest={} sat/vB", net.label(), fees.fastest);
    }

    // --- EVM: chainlist discovery + chainId verification + balance reads ---
    for chain in [EvmChain::EthSepolia, EvmChain::BscTestnet] {
        let assets = futures::executor::block_on(svc.evm_refresh_assets(chain))
            .unwrap()
            .unwrap();
        assert!(!assets.assets.is_empty());
        println!(
            "EVM {} rpc={} assets={:?}",
            chain.short_label(),
            assets.rpc_url,
            assets
                .assets
                .iter()
                .map(|a| format!("{}={}", a.symbol, a.balance))
                .collect::<Vec<_>>()
        );
        let info = svc.evm_rpc_info(chain);
        assert_eq!(info.current_url.as_deref(), Some(assets.rpc_url.as_str()));
    }

    // --- Solana: genesis-verified RPC, native + SPL balances, fee tiers ---
    for network in SolNetwork::ALL {
        let assets = futures::executor::block_on(svc.sol_refresh_assets(network))
            .unwrap()
            .unwrap();
        assert_eq!(assets.network, network);
        // Native SOL must be listed; its position is not part of the contract.
        assert!(
            assets
                .assets
                .iter()
                .any(|a| matches!(a.asset, SolAssetKind::Native)),
            "native SOL missing from {network:?} assets"
        );
        println!(
            "Solana {} rpc={} assets={:?}",
            network.short_label(),
            assets.rpc_url,
            assets
                .assets
                .iter()
                .map(|a| format!("{}={}", a.symbol, a.balance))
                .collect::<Vec<_>>()
        );
        let fees = futures::executor::block_on(svc.sol_fees(network))
            .unwrap()
            .unwrap();
        assert_eq!(fees.tiers.len(), 3);
    }
}
