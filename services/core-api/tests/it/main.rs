//! Single integration-test binary (one link step). Each module maps to blueprint test IDs.
mod common;

mod approvals_sec08;
mod auth_sec06_07;
mod events_auto;
mod gateway_sec09;
mod http_basics;
mod rbac_sec04;
mod rls_sec01_02;

/// Skip helper: `let Some(t) = app!() else { return };`
#[macro_export]
macro_rules! app {
    () => {
        $crate::common::spawn().await
    };
}
