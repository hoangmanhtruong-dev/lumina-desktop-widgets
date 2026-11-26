//! Windows Store entitlement for the optional Lumina Pro add-on.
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

pub const OFFER: &str = "lumina_pro";
static OWNED: AtomicBool = AtomicBool::new(false);

pub fn owned() -> bool {
    if cfg!(feature = "dev-pro") {
        return true;
    }
    OWNED.load(Ordering::Relaxed)
}

pub fn pro_face(key: &str) -> bool {
    matches!(key, "studio-analog" | "neon-flip" | "minimal-digital")
}

pub fn face_available(key: &str) -> bool {
    !pro_face(key) || owned()
}

pub struct StorePro {
    context: Option<StoreContext>,
    initialized: bool,
    license: Option<IAsyncOperation<StoreAppLicense>>,
    catalog: Option<IAsyncOperation<StoreProductQueryResult>>,
    purchase: Option<IAsyncOperation<StorePurchaseResult>>,
    price: Option<String>,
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
            price: None,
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
                let tokens: IIterable<HSTRING> = vec![HSTRING::from(OFFER)].into();
                self.catalog = Some(context.GetAssociatedStoreProductsByInAppOfferTokenAsync(&tokens)?);
            }
            Ok(())
        });
        self.status = if result.is_ok() { Status::Checking } else { Status::Unavailable };
    }

    pub fn price(&self) -> Option<&str> {
        if owned() || self.purchase.is_some() || self.license.is_some() || self.catalog.is_some() {
            return None;
        }
        self.price.as_deref()
    }

    pub fn status(&self) -> Status {
        self.status
    }

    pub fn buy(&mut self, owner: windows_sys::Win32::Foundation::HWND) {
        if !crate::license::is_msix_package() || self.price().is_none() {
            return;
        }
        let result = self.context().and_then(|context| {
            let parent: IInitializeWithWindow = context.cast()?;
            unsafe { parent.Initialize(HWND(owner))?; }
            context.RequestPurchaseByInAppOfferTokenAsync(&HSTRING::from(OFFER))
        });
        match result {
            Ok(purchase) => {
                self.purchase = Some(purchase);
                self.status = Status::Purchasing;
            }
            Err(_) => self.status = Status::Unavailable,
        }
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
            self.price = self.catalog.take().unwrap().GetResults().and_then(|result| {
                result.ExtendedError()?.ok()?;
                let prices = result.Products()?;
                for entry in prices {
                    let product = entry.Value()?;
                    if product.InAppOfferToken()? == OFFER {
                        let price = product.Price()?.FormattedPrice()?.to_string();
                        return Ok((!price.is_empty()).then_some(price));
                    }
                }
                Ok(None)
            }).ok().flatten();
            if self.price.is_none() && !owned() {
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
        if item.InAppOfferToken()? == OFFER && item.IsActive()? {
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
