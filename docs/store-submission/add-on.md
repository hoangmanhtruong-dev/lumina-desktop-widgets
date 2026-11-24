# Lumina Desktop Widgets · Add-on draft

**Status:** intended to ship alongside app version 0.1.8. The add-on must be
created in Partner Center and verified with a Store-associated build before
publishing.

| Partner Center field | Proposed value |
|---|---|
| Parent | Lumina Desktop Widgets (9N1538015F2P) |
| Product type | Durable, one-time ownership |
| Internal product ID | `lumina_pro` (must match the app's offer token) |
| English title | Lumina Pro |
| Vietnamese title | Lumina Pro |
| Pricing | USD 2.99 one time, proposed US base price. Use Partner Center's regional prices. |
| Age rating | Use the parent rating if final content is cosmetic only and does not require a stricter rating |

## Included content

| Item | Deliverable |
|---|---|
| Clock faces | Three new faces for either clock: Studio Analog, Neon Flip and Minimal Digital |
The existing free controls and templates remain available. Coordinated styles
and saved desktop layouts are candidates for a later version.

## English listing draft

> Unlock three extra clock faces for both desktop clocks: Studio Analog, Neon Flip, and Minimal Digital. Lumina Pro is a one-time purchase for Lumina Desktop Widgets.

## Mô tả tiếng Việt

> Mở khóa ba mẫu cho cả hai đồng hồ desktop gồm Studio Analog, Neon Flip và Minimal Digital. Lumina Pro là gói mua một lần dành cho Lumina Desktop Widgets.

## Before publishing

- Create the Durable add-on under the parent product using Product ID `lumina_pro`. Record the Store ID assigned by Partner Center for test records. The app queries the product by its offer token.
- Verify StoreContext retrieves the associated product and localized price, opens the Store purchase dialog, and verifies the entitlement both at launch and after purchase. A missing Store account or a canceled purchase must leave the free features usable.
- Test purchase success, cancellation, existing ownership, reinstall, temporary network loss and switching Store accounts. Prepare screenshots of the actual new templates.
- Revisit the parent rating if the final add-on introduces content beyond cosmetic designs.

[Microsoft add-on submission guide](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/add-on/what-are-add-ons) · [Add-on age ratings](https://learn.microsoft.com/en-us/windows/apps/publish/publish-your-app/add-on/age-ratings)
