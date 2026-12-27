use crate::error::Result;
use crate::state::AppState;
use crate::types::{Account, AccountView};

/// All configured accounts, redacted for display.
pub fn list(state: &AppState) -> Result<Vec<AccountView>> {
    let cfg = state.config.lock().unwrap();
    Ok(cfg.accounts.iter().map(|a| a.redacted()).collect())
}

pub fn add(state: &AppState, account: Account) -> Result<()> {
    let mut cfg = state.config.lock().unwrap();
    match cfg
        .accounts
        .iter_mut()
        .find(|a| a.email == account.email && a.provider == account.provider)
    {
        Some(existing) => *existing = account,
        None => cfg.accounts.push(account),
    }
    cfg.save_to(&state.config_path)
}

pub fn update(state: &AppState, account: Account) -> Result<()> {
    let mut cfg = state.config.lock().unwrap();
    if let Some(a) = cfg.accounts.iter_mut().find(|a| a.id == account.id) {
        *a = account;
    }
    cfg.save_to(&state.config_path)
}
