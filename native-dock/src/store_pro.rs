//! Windows Store entitlement for the optional Lumina Pro add-ons
//! (Monthly subscription with free trial, Yearly subscription, and Lifetime durable).
use std::sync::atomic::{AtomicBool, Ordering};
use windows::{
    core::{Interface, HSTRING},
    Services::Store::{
        StoreAppLicense, StoreContext, StoreProductQueryResult, StorePurchaseResult,
        StorePurchaseStatus,
    },
    Win32::{
        Foundation::HWND,
        System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_SINGLETHREADED},
        UI::Shell::IInitializeWithWindow,
    },
};
use windows_collections::IIterable;
use windows_future::{AsyncStatus, IAsyncOperation};

pub const OFFER_MONTHLY: &str = "lumina_pro_monthly";
pub const OFFER_YEARLY: &str = "lumina_pro_yearly";
pub const OFFER_LIFETIME: &str = "lumina_pro";
pub const OFFER: &str = OFFER_LIFETIME;
pub const ALL_OFFERS: [&str; 3] = [OFFER_MONTHLY, OFFER_YEARLY, OFFER_LIFETIME];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    Monthly = 0,
    Yearly = 1,
    Lifetime = 2,
}

impl Plan {
    pub const fn offer_token(self) -> &'static str {
        match self {
            Plan::Monthly => OFFER_MONTHLY,
            Plan::Yearly => OFFER_YEARLY,
            Plan::Lifetime => OFFER_LIFETIME,
        }
    }

    pub const fn index(self) -> usize {
        self as usize
    }
}

static OWNED: AtomicBool = AtomicBool::new(false);

pub fn owned() -> bool {
    if cfg!(feature = "dev-pro") {
        return true;
    }
    OWNED.load(Ordering::Relaxed)
}

pub fn pro_face(key: &str) -> bool {
    !matches!(key, "lumen" | "paper")
}

pub fn face_available(key: &str) -> bool {
    !pro_face(key) || owned()
}

/// Unified Free vs Pro template gate across ALL Lumina Widgets:
/// Every widget offers 2 clean, simple templates for Free users; all rich,
/// artistic, 120Hz, and studio templates belong to Lumina Pro.
pub fn is_pro_template(preview: crate::widget_templates::Preview, key: &str) -> bool {
    use crate::widget_templates::Preview;
    match preview {
        Preview::Clock => pro_face(key),
        Preview::Timer => !matches!(key, "standard" | "compact"),
        Preview::Music => !matches!(key, "standard" | "compact"),
        Preview::Calendar => !matches!(key, "lumen" | "agenda"),
        Preview::Weather | Preview::Monitor | Preview::Power => {
            !matches!(key, "standard" | "compact")
        }
        Preview::Notes => !matches!(key, "lumen" | "index"),
        Preview::Controls | Preview::Dock | Preview::Layout => false,
    }
}

pub fn template_available(preview: crate::widget_templates::Preview, key: &str) -> bool {
    !is_pro_template(preview, key) || crate::desktop_mode::config::has_pro_access()
}

pub struct StorePro {
    context: Option<StoreContext>,
    initialized: bool,
    license: Option<IAsyncOperation<StoreAppLicense>>,
    catalog: Option<IAsyncOperation<StoreProductQueryResult>>,
    purchase: Option<IAsyncOperation<StorePurchaseResult>>,
    prices: [Option<String>; 3],
    status: Status,
}

#[derive(Default, Clone, Copy)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    Purchasing,
    Unavailable,
    NotPurchased,
}

impl Default for StorePro {
    fn default() -> Self {
        Self {
            context: None,
            initialized: false,
            license: None,
            catalog: None,
            purchase: None,
            prices: [None, None, None],
            status: Status::Idle,
        }
    }
}

impl StorePro {
    fn context(&mut self) -> windows::core::Result<StoreContext> {
        if let Some(context) = &self.context {
            return Ok(context.clone());
        }
        if !self.initialized {
            unsafe { RoInitialize(RO_INIT_SINGLETHREADED)?; }
            self.initialized = true;
        }
        let context = StoreContext::GetDefault()?;
        self.context = Some(context.clone());
        Ok(context)
    }

    pub fn refresh(&mut self, catalog: bool) {
        if !crate::license::is_msix_package() || self.purchase.is_some() {
            return;
        }
        let result = self.context().and_then(|context| {
            if self.license.is_none() {
                self.license = Some(context.GetAppLicenseAsync()?);
            }
            if catalog && self.catalog.is_none() {
                let tokens: IIterable<HSTRING> = ALL_OFFERS
                    .iter()
                    .map(|t| HSTRING::from(*t))
                    .collect::<Vec<_>>()
                    .into();
                self.catalog = Some(context.GetAssociatedStoreProductsByInAppOfferTokenAsync(&tokens)?);
            }
            Ok(())
        });
        self.status = if result.is_ok() { Status::Checking } else { Status::Unavailable };
    }

    pub fn price_for(&self, plan: Plan) -> Option<&str> {
        if owned() || self.purchase.is_some() || self.license.is_some() || self.catalog.is_some() {
            return None;
        }
        self.prices[plan.index()].as_deref()
    }

    pub fn price(&self) -> Option<&str> {
        self.price_for(Plan::Lifetime)
            .or_else(|| self.price_for(Plan::Yearly))
            .or_else(|| self.price_for(Plan::Monthly))
    }

    pub fn status(&self) -> Status {
        self.status
    }

    pub fn buy_plan(&mut self, owner: windows_sys::Win32::Foundation::HWND, plan: Plan) {
        if !crate::license::is_msix_package() || self.price_for(plan).is_none() {
            return;
        }
        let result = self.context().and_then(|context| {
            let parent: IInitializeWithWindow = context.cast()?;
            unsafe { parent.Initialize(HWND(owner))?; }
            context.RequestPurchaseByInAppOfferTokenAsync(&HSTRING::from(plan.offer_token()))
        });
        match result {
            Ok(purchase) => {
                self.purchase = Some(purchase);
                self.status = Status::Purchasing;
            }
            Err(_) => self.status = Status::Unavailable,
        }
    }

    pub fn buy(&mut self, owner: windows_sys::Win32::Foundation::HWND) {
        self.buy_plan(owner, Plan::Lifetime);
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if self.purchase.as_ref().is_some_and(|op| op.Status() != Ok(AsyncStatus::Started)) {
            let purchased = self.purchase.take().unwrap().GetResults().and_then(|result| result.Status());
            match purchased {
                Ok(StorePurchaseStatus::Succeeded | StorePurchaseStatus::AlreadyPurchased) => self.refresh(true),
                Ok(StorePurchaseStatus::NotPurchased) => self.status = Status::NotPurchased,
                _ => self.status = Status::Unavailable,
            }
            changed = true;
        }
        if self.license.as_ref().is_some_and(|op| op.Status() != Ok(AsyncStatus::Started)) {
            let result = self.license.take().unwrap().GetResults().and_then(read_license);
            match result {
                Ok(active) => {
                    OWNED.store(active, Ordering::Relaxed);
                    self.status = Status::Idle;
                }
                Err(_) => self.status = Status::Unavailable,
            }
            changed = true;
        }
        if self.catalog.as_ref().is_some_and(|op| op.Status() != Ok(AsyncStatus::Started)) {
            let mut next_prices: [Option<String>; 3] = [None, None, None];
            let _ = self.catalog.take().unwrap().GetResults().and_then(|result| {
                result.ExtendedError()?.ok()?;
                let products = result.Products()?;
                for entry in products {
                    let product = entry.Value()?;
                    let token = product.InAppOfferToken()?.to_string();
                    let price = product.Price()?.FormattedPrice()?.to_string();
                    if price.is_empty() {
                        continue;
                    }
                    if token == OFFER_MONTHLY {
                        next_prices[Plan::Monthly.index()] = Some(price);
                    } else if token == OFFER_YEARLY {
                        next_prices[Plan::Yearly.index()] = Some(price);
                    } else if token == OFFER_LIFETIME {
                        next_prices[Plan::Lifetime.index()] = Some(price);
                    }
                }
                Ok(())
            });
            self.prices = next_prices;
            let any_price = self.prices.iter().any(|p| p.is_some());
            if !any_price && !owned() {
                self.status = Status::Unavailable;
            } else if self.license.is_none() && matches!(self.status, Status::Checking) {
                self.status = Status::Idle;
            }
            changed = true;
        }
        changed
    }
}

fn read_license(license: StoreAppLicense) -> windows::core::Result<bool> {
    for entry in license.AddOnLicenses()? {
        let item = entry.Value()?;
        let token = item.InAppOfferToken()?.to_string();
        if ALL_OFFERS.iter().any(|&offer| offer == token) && item.IsActive()? {
            return Ok(true);
        }
    }
    Ok(false)
}

impl Drop for StorePro {
    fn drop(&mut self) {
        drop(self.purchase.take());
        drop(self.catalog.take());
        drop(self.license.take());
        drop(self.context.take());
        if self.initialized {
            unsafe { RoUninitialize(); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_three_pro_plans_map_to_expected_store_offer_tokens() {
        assert_eq!(Plan::Monthly.offer_token(), "lumina_pro_monthly");
        assert_eq!(Plan::Yearly.offer_token(), "lumina_pro_yearly");
        assert_eq!(Plan::Lifetime.offer_token(), "lumina_pro");
        assert_eq!(ALL_OFFERS, ["lumina_pro_monthly", "lumina_pro_yearly", "lumina_pro"]);
    }
}
