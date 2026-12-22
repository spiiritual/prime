use super::image_assets::{cache_store_images, fetch_store_metadata};
use super::loadout::SkinDisplay;
use super::*;
use crate::login::session::{ApiIdentity, resolve_credentials};

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::ui) struct StorefrontResult {
    pub(in crate::ui) account_id: AccountId,
    pub(in crate::ui) summary: StoreSummary,
    pub(in crate::ui) session: AuthSession,
    pub(in crate::ui) launcher_session: Option<LauncherSessionBackup>,
    pub(in crate::ui) identity: ApiIdentity,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::ui) struct StoreSummary {
    pub(in crate::ui) currency_balances: Vec<CurrencyBalanceDisplay>,
    pub(in crate::ui) currency_balance_error: Option<String>,
    pub(in crate::ui) featured_bundles: Vec<StoreBundleDisplay>,
    pub(in crate::ui) daily_offers: Vec<StoreOfferDisplay>,
    pub(in crate::ui) daily_remaining_seconds: i64,
    pub(in crate::ui) bundle_remaining_seconds: i64,
    pub(in crate::ui) night_market_remaining_seconds: Option<i64>,
    pub(in crate::ui) loaded_at: iced::time::Instant,
    pub(in crate::ui) night_market_offers: Vec<StoreOfferDisplay>,
    pub(in crate::ui) accessory_remaining_seconds: Option<i64>,
    pub(in crate::ui) accessory_offers: Vec<StoreAccessoryDisplay>,
}

impl StoreSummary {
    pub(in crate::ui) fn from_response(
        response: StorefrontResponse,
        skins: &SkinCatalog,
        bundles: &BundleCatalog,
        currencies: &CurrencyCatalog,
        accessories: &AccessoryCatalog,
    ) -> Self {
        Self::from_response_at(
            response,
            skins,
            bundles,
            currencies,
            accessories,
            iced::time::Instant::now(),
        )
    }

    pub(in crate::ui) fn from_response_at(
        response: StorefrontResponse,
        skins: &SkinCatalog,
        bundles: &BundleCatalog,
        currencies: &CurrencyCatalog,
        accessories: &AccessoryCatalog,
        loaded_at: iced::time::Instant,
    ) -> Self {
        let featured_bundles = if response.featured_bundle.bundles.is_empty() {
            std::iter::once(&response.featured_bundle.bundle)
                .map(|bundle| store_bundle_display(bundle, skins, bundles, currencies, accessories))
                .collect()
        } else {
            response
                .featured_bundle
                .bundles
                .iter()
                .map(|bundle| store_bundle_display(bundle, skins, bundles, currencies, accessories))
                .collect()
        };
        let night_market_remaining_seconds = response
            .bonus_store
            .as_ref()
            .map(|store| store.bonus_store_remaining_duration_in_seconds);
        let night_market_offers = response
            .bonus_store
            .as_ref()
            .map(|store| {
                store
                    .bonus_store_offers
                    .iter()
                    .map(|offer| bonus_store_offer_display(offer, skins, currencies))
                    .collect()
            })
            .unwrap_or_default();
        let daily_offers = response
            .skins_panel_layout
            .single_item_offers
            .iter()
            .map(|offer_id| {
                let matching_offer = response
                    .skins_panel_layout
                    .single_item_store_offers
                    .iter()
                    .find(|offer| offer.offer_id == *offer_id);

                store_offer_display(offer_id, matching_offer, 0, skins, currencies)
            })
            .collect();
        let accessory_remaining_seconds = response
            .accessory_store
            .as_ref()
            .map(|store| store.accessory_store_remaining_duration_in_seconds);
        let accessory_offers = response
            .accessory_store
            .as_ref()
            .map(|store| {
                store
                    .accessory_store_offers
                    .iter()
                    .map(|offer| accessory_store_offer_display(offer, accessories, currencies))
                    .collect()
            })
            .unwrap_or_default();

        Self {
            currency_balances: Vec::new(),
            currency_balance_error: None,
            featured_bundles,
            daily_offers,
            daily_remaining_seconds: response
                .skins_panel_layout
                .single_item_offers_remaining_duration_in_seconds,
            bundle_remaining_seconds: response
                .featured_bundle
                .bundle_remaining_duration_in_seconds,
            night_market_remaining_seconds,
            loaded_at,
            night_market_offers,
            accessory_remaining_seconds,
            accessory_offers,
        }
    }

    pub(in crate::ui) fn daily_remaining_seconds_at(&self, now: iced::time::Instant) -> i64 {
        remaining_seconds_at(self.daily_remaining_seconds, self.loaded_at, now)
    }

    /// Each featured bundle has its own end time; the shared one is the fallback when Riot
    /// doesn't report one for the bundle.
    pub(in crate::ui) fn featured_bundle_remaining_seconds_at(
        &self,
        bundle: &StoreBundleDisplay,
        now: iced::time::Instant,
    ) -> i64 {
        remaining_seconds_at(
            bundle
                .remaining_seconds
                .unwrap_or(self.bundle_remaining_seconds),
            self.loaded_at,
            now,
        )
    }

    pub(in crate::ui) fn night_market_remaining_seconds_at(&self, now: iced::time::Instant) -> i64 {
        self.night_market_remaining_seconds
            .map(|seconds| remaining_seconds_at(seconds, self.loaded_at, now))
            .unwrap_or(0)
    }

    pub(in crate::ui) fn accessory_remaining_seconds_at(&self, now: iced::time::Instant) -> i64 {
        self.accessory_remaining_seconds
            .map(|seconds| remaining_seconds_at(seconds, self.loaded_at, now))
            .unwrap_or(0)
    }

    pub(in crate::ui) fn is_expired_at(&self, now: iced::time::Instant) -> bool {
        // A section the server already reported as 0 cannot trigger a reload, or the shop would
        // reload on every tick.
        let reached_reset = |original_seconds: i64| {
            original_seconds > 0 && remaining_seconds_at(original_seconds, self.loaded_at, now) <= 0
        };

        reached_reset(self.daily_remaining_seconds)
            || reached_reset(self.bundle_remaining_seconds)
            || self
                .featured_bundles
                .iter()
                .filter_map(|bundle| bundle.remaining_seconds)
                .any(reached_reset)
            || self
                .night_market_remaining_seconds
                .is_some_and(reached_reset)
            || self.accessory_remaining_seconds.is_some_and(reached_reset)
    }
}

pub(in crate::ui) fn remaining_seconds_at(
    original_seconds: i64,
    loaded_at: iced::time::Instant,
    now: iced::time::Instant,
) -> i64 {
    let elapsed_seconds = now
        .checked_duration_since(loaded_at)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);

    original_seconds.saturating_sub(elapsed_seconds).max(0)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::ui) struct StoreOfferDisplay {
    pub(in crate::ui) skin: SkinDisplay,
    pub(in crate::ui) price: Option<OfferPrice>,
    pub(in crate::ui) original_price: Option<OfferPrice>,
    pub(in crate::ui) discount_percent: i64,
}

impl StoreOfferDisplay {
    #[cfg(test)]
    pub(in crate::ui) fn label(&self) -> String {
        let mut label = self.skin.display_name.clone();

        if let Some(price) = &self.price {
            if let Some(original_price) = &self.original_price {
                label.push_str(&format!(
                    " ({} -> {})",
                    original_price.label(),
                    price.label()
                ));
            } else {
                label.push_str(&format!(" ({})", price.label()));
            }
        }

        if self.discount_percent > 0 {
            label.push_str(&format!(", {}% off", self.discount_percent));
        }

        label
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::ui) struct StoreAccessoryDisplay {
    pub(in crate::ui) accessory: AccessoryDisplay,
    pub(in crate::ui) kind: Option<AccessoryKind>,
    pub(in crate::ui) price: Option<OfferPrice>,
}

/// What an accessory offer gives, from the store's item type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::ui) enum AccessoryKind {
    Buddy,
    Spray,
    PlayerCard,
    Title,
    Flex,
}

impl AccessoryKind {
    /// Riot's item type IDs, as listed at valapidocs.techchrism.me.
    fn from_item_type_id(id: &str) -> Option<Self> {
        match id.to_ascii_lowercase().as_str() {
            "dd3bf334-87f3-40bd-b043-682a57a8dc3a" => Some(Self::Buddy),
            "d5f120f8-ff8c-4aac-92ea-f2b5acbe9475" => Some(Self::Spray),
            "3f296c07-64c3-494c-923b-fe692a4fa1bd" => Some(Self::PlayerCard),
            "de7caa6b-adf7-4588-bbd1-143831e786c6" => Some(Self::Title),
            "03a572de-4234-31ed-d344-ababa488f981" => Some(Self::Flex),
            _ => None,
        }
    }

    pub(in crate::ui) fn label(self) -> &'static str {
        match self {
            Self::Buddy => "Gun Buddy",
            Self::Spray => "Spray",
            Self::PlayerCard => "Player Card",
            Self::Title => "Title",
            Self::Flex => "Flex",
        }
    }
}

impl StoreAccessoryDisplay {
    #[cfg(test)]
    pub(in crate::ui) fn label(&self) -> String {
        let mut label = self.accessory.display_name.clone();

        if let Some(price) = &self.price {
            label.push_str(&format!(" ({})", price.label()));
        }

        label
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::ui) struct StoreBundleDisplay {
    /// The storefront's own ID, which tells apart two bundles with the same content.
    pub(in crate::ui) store_id: String,
    pub(in crate::ui) bundle: BundleDisplay,
    pub(in crate::ui) price: Option<OfferPrice>,
    pub(in crate::ui) original_price: Option<OfferPrice>,
    pub(in crate::ui) discount_percent: i64,
    pub(in crate::ui) item_count: i64,
    pub(in crate::ui) rarity: Option<String>,
    /// Seconds left when the shop loaded, if Riot reported this bundle's own end time.
    pub(in crate::ui) remaining_seconds: Option<i64>,
    pub(in crate::ui) items: Vec<BundleItemDisplay>,
}

/// One thing a bundle gives, with its price when bought on its own.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::ui) struct BundleItemDisplay {
    pub(in crate::ui) item: BundleItem,
    /// `None` when the item only comes with the bundle, such as a title.
    pub(in crate::ui) price: Option<OfferPrice>,
}

impl BundleItemDisplay {
    pub(in crate::ui) fn cached_icon(&self) -> Option<&PathBuf> {
        match &self.item {
            BundleItem::Skin(skin) => skin.cached_icon.as_ref(),
            BundleItem::Accessory { accessory, .. } => accessory.cached_icon.as_ref(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::ui) enum BundleItem {
    Skin(SkinDisplay),
    Accessory {
        accessory: AccessoryDisplay,
        kind: Option<AccessoryKind>,
    },
}

impl StoreBundleDisplay {
    pub(in crate::ui) fn item_count_label(&self) -> String {
        match self.item_count {
            1 => "1 item".to_string(),
            count => format!("{count} items"),
        }
    }

    #[cfg(test)]
    pub(in crate::ui) fn label(&self) -> String {
        let mut label = self.bundle.display_name.clone();

        if let Some(price) = &self.price {
            label.push_str(&format!(" ({})", price.label()));
        }

        label.push_str(&format!(", {}", self.item_count_label()));
        label
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::ui) struct OfferPrice {
    pub(in crate::ui) amount: i64,
    pub(in crate::ui) currency: CurrencyDisplay,
}

impl OfferPrice {
    #[cfg(test)]
    pub(in crate::ui) fn label(&self) -> String {
        format!(
            "{} {}",
            format_whole_number(self.amount),
            self.currency.display_name
        )
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::ui) struct CurrencyBalanceDisplay {
    pub(in crate::ui) amount: i64,
    pub(in crate::ui) currency: CurrencyDisplay,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::ui) struct CurrencyDisplay {
    pub(in crate::ui) uuid: String,
    pub(in crate::ui) display_name: String,
    pub(in crate::ui) display_icon: Option<String>,
}

impl From<ResolvedCurrency> for CurrencyDisplay {
    fn from(currency: ResolvedCurrency) -> Self {
        Self {
            uuid: currency.uuid,
            display_name: shop_currency_name(&currency.display_name),
            display_icon: currency.display_icon,
        }
    }
}

const VALORANT_POINTS_UUID: &str = "85ad13f7-3d1b-5128-9eb2-7cd8ee0b5741";
pub(in crate::ui) const RADIANITE_POINTS_UUID: &str = "e59aa87c-4cbf-517a-5983-6e81511be9b7";
const KINGDOM_CREDITS_UUID: &str = "85ca954a-41f2-ce94-9b45-8ca3dd39a00d";

pub(in crate::ui) fn shop_currency_name(display_name: &str) -> String {
    known_shop_currency_name(display_name)
        .unwrap_or(display_name)
        .to_string()
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::ui) struct BundleDisplay {
    pub(in crate::ui) uuid: String,
    pub(in crate::ui) display_name: String,
    pub(in crate::ui) display_icon: Option<String>,
    pub(in crate::ui) viewer_icon: Option<String>,
    pub(in crate::ui) cached_icon: Option<PathBuf>,
}

impl From<ResolvedBundle> for BundleDisplay {
    fn from(bundle: ResolvedBundle) -> Self {
        Self {
            uuid: bundle.uuid,
            display_name: bundle.display_name,
            display_icon: bundle.display_icon,
            viewer_icon: bundle.viewer_icon,
            cached_icon: None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::ui) struct AccessoryDisplay {
    pub(in crate::ui) uuid: String,
    pub(in crate::ui) display_name: String,
    pub(in crate::ui) display_icon: Option<String>,
    pub(in crate::ui) viewer_icon: Option<String>,
    pub(in crate::ui) cached_icon: Option<PathBuf>,
}

impl From<ResolvedAccessory> for AccessoryDisplay {
    fn from(accessory: ResolvedAccessory) -> Self {
        Self {
            uuid: accessory.uuid,
            display_name: accessory.display_name,
            display_icon: accessory.display_icon,
            viewer_icon: accessory.viewer_icon,
            cached_icon: None,
        }
    }
}

pub(in crate::ui) fn store_offer_display(
    offer_id: &str,
    offer: Option<&StoreOffer>,
    discount_percent: i64,
    skins: &SkinCatalog,
    currencies: &CurrencyCatalog,
) -> StoreOfferDisplay {
    let direct = skins.resolve(offer_id);
    let skin = if direct.display_name != offer_id {
        SkinDisplay::from(direct)
    } else {
        offer
            .and_then(|offer| offer.rewards.first())
            .map(|reward| SkinDisplay::from(skins.resolve(&reward.item_id)))
            .unwrap_or_else(|| SkinDisplay::from(direct))
    };
    let price = offer.and_then(|offer| offer_price(&offer.cost, currencies));

    StoreOfferDisplay {
        skin,
        price,
        original_price: None,
        discount_percent,
    }
}

pub(in crate::ui) fn bonus_store_offer_display(
    offer: &BonusStoreOffer,
    skins: &SkinCatalog,
    currencies: &CurrencyCatalog,
) -> StoreOfferDisplay {
    let skin = offer
        .offer
        .rewards
        .first()
        .map(|reward| SkinDisplay::from(skins.resolve(&reward.item_id)))
        .unwrap_or_else(|| SkinDisplay::from(skins.resolve(&offer.offer.offer_id)));
    let discounted_price = offer_price(&offer.discount_costs, currencies);
    let base_price = offer_price(&offer.offer.cost, currencies);
    let price = discounted_price.clone().or_else(|| base_price.clone());
    let original_price = base_price.filter(|base_price| {
        discounted_price
            .as_ref()
            .is_some_and(|discounted_price| discounted_price != base_price)
    });

    StoreOfferDisplay {
        skin,
        price,
        original_price,
        discount_percent: offer.discount_percent,
    }
}

pub(in crate::ui) fn accessory_store_offer_display(
    offer: &AccessoryStoreOffer,
    accessories: &AccessoryCatalog,
    currencies: &CurrencyCatalog,
) -> StoreAccessoryDisplay {
    let reward = offer.offer.rewards.first();
    let accessory = reward
        .map(|reward| AccessoryDisplay::from(accessories.resolve(&reward.item_id)))
        .unwrap_or_else(|| AccessoryDisplay::from(accessories.resolve(&offer.offer.offer_id)));
    let kind = reward.and_then(|reward| AccessoryKind::from_item_type_id(&reward.item_type_id));
    let price = offer_price(&offer.offer.cost, currencies);

    StoreAccessoryDisplay {
        accessory,
        kind,
        price,
    }
}

pub(in crate::ui) fn store_bundle_display(
    bundle: &StoreBundle,
    skins: &SkinCatalog,
    bundles: &BundleCatalog,
    currencies: &CurrencyCatalog,
    accessories: &AccessoryCatalog,
) -> StoreBundleDisplay {
    let direct = bundles.resolve(&bundle.data_asset_id);
    let resolved = if direct.display_name != bundle.data_asset_id {
        direct
    } else {
        bundles.resolve(&bundle.id)
    };
    let rarity = strongest_bundle_rarity(bundle, skins);
    let item_count = bundle.items.len() as i64;
    let price = bundle_price(bundle, currencies);
    let original_price = bundle_original_price(bundle, currencies).filter(|original| {
        price.as_ref().is_some_and(|price| {
            price.currency == original.currency && original.amount > price.amount
        })
    });
    let discount_percent = match (&price, &original_price) {
        (Some(price), Some(original)) => {
            // Rounded to the nearest percent, as the game shows it.
            ((original.amount - price.amount) * 100 + original.amount / 2) / original.amount
        }
        _ => 0,
    };

    let items = bundle
        .items
        .iter()
        .map(|item| BundleItemDisplay {
            item: match AccessoryKind::from_item_type_id(&item.item.item_type_id) {
                Some(kind) => BundleItem::Accessory {
                    accessory: AccessoryDisplay::from(accessories.resolve(&item.item.item_id)),
                    kind: Some(kind),
                },
                None => BundleItem::Skin(SkinDisplay::from(skins.resolve(&item.item.item_id))),
            },
            price: (item.base_price > 0).then(|| OfferPrice {
                amount: item.base_price,
                currency: currency_display_for_id(&item.currency_id, currencies),
            }),
        })
        .collect();

    StoreBundleDisplay {
        store_id: bundle.id.clone(),
        bundle: BundleDisplay::from(resolved),
        price,
        original_price,
        discount_percent,
        item_count,
        rarity,
        remaining_seconds: Some(bundle.duration_remaining_in_seconds)
            .filter(|seconds| *seconds > 0),
        items,
    }
}

pub(in crate::ui) fn bundle_price(
    bundle: &StoreBundle,
    currencies: &CurrencyCatalog,
) -> Option<OfferPrice> {
    bundle
        .total_discounted_cost
        .as_ref()
        .and_then(|costs| offer_price(costs, currencies))
        .or_else(|| {
            bundle
                .total_base_cost
                .as_ref()
                .and_then(|costs| offer_price(costs, currencies))
        })
        .or_else(|| summed_bundle_item_price(bundle, currencies))
}

/// The bundle's price before its discount.
fn bundle_original_price(bundle: &StoreBundle, currencies: &CurrencyCatalog) -> Option<OfferPrice> {
    match (&bundle.total_base_cost, &bundle.total_discounted_cost) {
        (Some(costs), _) => offer_price(costs, currencies),
        (None, None) => summed_bundle_items(bundle, currencies, |item| item.base_price),
        (None, Some(_)) => None,
    }
}

pub(in crate::ui) fn summed_bundle_item_price(
    bundle: &StoreBundle,
    currencies: &CurrencyCatalog,
) -> Option<OfferPrice> {
    summed_bundle_items(bundle, currencies, |item| {
        // A 100% discount makes the item free, so its discounted price of 0 is the real one.
        if item.discount_percent > 0 || item.discounted_price > 0 {
            item.discounted_price
        } else {
            item.base_price
        }
    })
}

fn summed_bundle_items(
    bundle: &StoreBundle,
    currencies: &CurrencyCatalog,
    price_of: impl Fn(&crate::riot::models::BundleItem) -> i64,
) -> Option<OfferPrice> {
    let currency_id = bundle
        .currency_id
        .trim()
        .is_empty()
        .then(|| bundle.items.first().map(|item| item.currency_id.as_str()))
        .flatten()
        .unwrap_or(bundle.currency_id.as_str());

    if currency_id.trim().is_empty() || bundle.items.is_empty() {
        return None;
    }

    let amount = bundle
        .items
        .iter()
        .filter(|item| item.currency_id.eq_ignore_ascii_case(currency_id))
        .map(price_of)
        .sum();

    Some(OfferPrice {
        amount,
        currency: currency_display_for_id(currency_id, currencies),
    })
}

pub(in crate::ui) fn strongest_bundle_rarity(
    bundle: &StoreBundle,
    skins: &SkinCatalog,
) -> Option<String> {
    bundle
        .items
        .iter()
        .filter_map(|item| skins.resolve(&item.item.item_id).rarity)
        .max_by_key(|rarity| rarity_rank(rarity))
}

pub(in crate::ui) fn rarity_rank(rarity: &str) -> usize {
    RarityTier::from_name(rarity).map_or(0, RarityTier::rank)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::ui) enum RarityTier {
    Select,
    Deluxe,
    Premium,
    Ultra,
    Exclusive,
}

impl RarityTier {
    pub(in crate::ui) fn from_name(rarity: &str) -> Option<Self> {
        let rarity = rarity.to_ascii_lowercase();

        if rarity.contains("exclusive") {
            Some(Self::Exclusive)
        } else if rarity.contains("ultra") {
            Some(Self::Ultra)
        } else if rarity.contains("premium") {
            Some(Self::Premium)
        } else if rarity.contains("deluxe") {
            Some(Self::Deluxe)
        } else if rarity.contains("select") {
            Some(Self::Select)
        } else {
            None
        }
    }

    /// The game's own order, from its content tiers: Ultra is the highest.
    pub(in crate::ui) fn rank(self) -> usize {
        match self {
            Self::Select => 1,
            Self::Deluxe => 2,
            Self::Premium => 3,
            Self::Exclusive => 4,
            Self::Ultra => 5,
        }
    }

    pub(in crate::ui) fn label(self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::Deluxe => "Deluxe",
            Self::Premium => "Premium",
            Self::Ultra => "Ultra",
            Self::Exclusive => "Exclusive",
        }
    }

    /// The tier's highlight color in the game.
    pub(in crate::ui) fn highlight_rgb(self) -> [u8; 3] {
        match self {
            Self::Select => [0x5a, 0x9f, 0xe2],
            Self::Deluxe => [0x00, 0x95, 0x87],
            Self::Premium => [0xd1, 0x54, 0x8d],
            Self::Exclusive => [0xf5, 0x95, 0x5b],
            Self::Ultra => [0xfa, 0xd6, 0x63],
        }
    }
}

pub(in crate::ui) fn offer_price(
    costs: &std::collections::HashMap<String, i64>,
    currencies: &CurrencyCatalog,
) -> Option<OfferPrice> {
    let (currency_id, amount) = costs.iter().min_by(|left, right| left.0.cmp(right.0))?;

    Some(OfferPrice {
        amount: *amount,
        currency: currency_display_for_id(currency_id, currencies),
    })
}

pub(in crate::ui) fn currency_balances_from_wallet(
    wallet: &WalletResponse,
    currencies: &CurrencyCatalog,
) -> Vec<CurrencyBalanceDisplay> {
    let mut balances = wallet
        .balances
        .iter()
        .filter_map(|(currency_id, amount)| {
            let currency = currency_display_for_id(currency_id, currencies);

            shop_currency_rank(&currency.uuid, &currency.display_name).map(|_| {
                CurrencyBalanceDisplay {
                    amount: *amount,
                    currency,
                }
            })
        })
        .collect::<Vec<_>>();

    balances.sort_by(|left, right| {
        shop_currency_rank(&left.currency.uuid, &left.currency.display_name)
            .unwrap_or(usize::MAX)
            .cmp(
                &shop_currency_rank(&right.currency.uuid, &right.currency.display_name)
                    .unwrap_or(usize::MAX),
            )
            .then_with(|| left.currency.display_name.cmp(&right.currency.display_name))
    });
    balances
}

pub(in crate::ui) fn currency_display_for_id(
    currency_id: &str,
    currencies: &CurrencyCatalog,
) -> CurrencyDisplay {
    let resolved = currencies.resolve(currency_id);
    let fallback_name = known_shop_currency_name(currency_id);
    let display_name = if resolved.display_name.eq_ignore_ascii_case(currency_id) {
        fallback_name
            .map(str::to_string)
            .unwrap_or_else(|| shop_currency_name(&resolved.display_name))
    } else {
        shop_currency_name(&resolved.display_name)
    };

    CurrencyDisplay {
        uuid: resolved.uuid,
        display_name,
        display_icon: resolved.display_icon,
    }
}

fn known_shop_currency_name(value: &str) -> Option<&'static str> {
    let value = value.trim();

    if value.eq_ignore_ascii_case(VALORANT_POINTS_UUID)
        || value.eq_ignore_ascii_case("vp")
        || value.eq_ignore_ascii_case("valorant points")
        || value.eq_ignore_ascii_case("valorant point")
    {
        Some("VP")
    } else if value.eq_ignore_ascii_case(RADIANITE_POINTS_UUID)
        || value.eq_ignore_ascii_case("radianite")
        || value.eq_ignore_ascii_case("radianite points")
        || value.eq_ignore_ascii_case("radianite point")
    {
        Some("Radianite")
    } else if value.eq_ignore_ascii_case(KINGDOM_CREDITS_UUID)
        || value.eq_ignore_ascii_case("kingdom credits")
        || value.eq_ignore_ascii_case("kingdom credit")
        || value.eq_ignore_ascii_case("kc")
    {
        Some("Kingdom Credits")
    } else {
        None
    }
}

fn shop_currency_rank(uuid: &str, display_name: &str) -> Option<usize> {
    let name = known_shop_currency_name(uuid).or_else(|| known_shop_currency_name(display_name))?;

    match name {
        "VP" => Some(0),
        "Radianite" => Some(1),
        "Kingdom Credits" => Some(2),
        _ => None,
    }
}

pub(in crate::ui) fn format_whole_number(amount: i64) -> String {
    let negative = amount.is_negative();
    let magnitude = if negative {
        -(amount as i128)
    } else {
        amount as i128
    };
    let digits = magnitude.to_string();
    let mut formatted = String::with_capacity(digits.len() + digits.len() / 3 + 1);

    for (index, digit) in digits.chars().rev().enumerate() {
        if index > 0 && index % 3 == 0 {
            formatted.push(',');
        }
        formatted.push(digit);
    }

    let mut formatted = formatted.chars().rev().collect::<String>();
    if negative {
        formatted.insert(0, '-');
    }
    formatted
}

/// A section's countdown as a clock, with days in front once there are any: "3d 04:12:55".
pub(in crate::ui) fn format_countdown(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let days = seconds / 86_400;
    let clock = format!(
        "{:02}:{:02}:{:02}",
        (seconds % 86_400) / 3600,
        (seconds % 3600) / 60,
        seconds % 60
    );

    if days > 0 {
        format!("{days}d {clock}")
    } else {
        clock
    }
}

/// A short time left, to the two largest units: "1d 06h", "5h 21m" or "12m".
pub(in crate::ui) fn format_time_left(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let days = seconds / 86_400;
    let hours = (seconds % 86_400) / 3600;
    let minutes = (seconds % 3600) / 60;

    if days > 0 {
        format!("{days}d {hours:02}h")
    } else if hours > 0 {
        format!("{hours}h {minutes:02}m")
    } else {
        // Under a minute still reads as a minute rather than "0m".
        format!("{}m", minutes.max(1))
    }
}

pub(in crate::ui) async fn fetch_storefront(
    account: AccountProfile,
    client_version: String,
    image_cache: ImageCache,
) -> Result<StorefrontResult, String> {
    let api = RiotApi::shared().map_err(|error| error.to_string())?;
    let login = account.login_input();
    // Signing in doesn't need the catalogs, nor the storefront the wallet, so each pair runs at
    // once.
    let (resolved, metadata) = iced::futures::join!(
        resolve_credentials(&api, &login, client_version),
        fetch_store_metadata()
    );
    let (resolved, metadata) = (resolved?, metadata?);
    let (storefront, wallet) = iced::futures::join!(
        api.storefront(&resolved.credentials),
        api.wallet(&resolved.credentials)
    );
    let mut summary = storefront
        .map(|response| {
            StoreSummary::from_response(
                response,
                &metadata.weapon_content.skins,
                &metadata.bundles,
                &metadata.currencies,
                &metadata.accessories,
            )
        })
        .map_err(|error| error.to_string())?;
    match wallet {
        Ok(wallet) => {
            summary.currency_balances =
                currency_balances_from_wallet(&wallet, &metadata.currencies);
            summary.currency_balance_error = None;
        }
        Err(error) => {
            summary.currency_balance_error = Some(error.to_string());
        }
    }
    cache_store_images(&mut summary, &image_cache).await;

    Ok(StorefrontResult {
        account_id: account.id,
        summary,
        session: resolved.session,
        launcher_session: resolved.launcher_session,
        identity: resolved.identity,
    })
}

#[cfg(test)]
pub(in crate::ui) mod tests {
    use super::*;
    use std::time::Duration;

    use crate::riot::content::{
        AccessoryCatalog, Buddy, BuddyLevel, BundleCatalog, CurrencyCatalog, SkinCatalog,
    };
    use crate::riot::models::{StorefrontResponse, WalletResponse};

    #[test]
    fn countdowns_read_as_a_clock_with_days_in_front() {
        assert_eq!(
            format_countdown(3 * 86_400 + 4 * 3600 + 12 * 60 + 55),
            "3d 04:12:55"
        );
        assert_eq!(format_countdown(14 * 3600 + 22 * 60 + 7), "14:22:07");
        assert_eq!(format_countdown(-5), "00:00:00");
    }

    #[test]
    fn time_left_keeps_the_two_largest_units() {
        assert_eq!(format_time_left(86_400 + 6 * 3600 + 59), "1d 06h");
        assert_eq!(format_time_left(5 * 3600 + 21 * 60), "5h 21m");
        assert_eq!(format_time_left(12 * 60 + 30), "12m");
        assert_eq!(format_time_left(59), "1m");
    }

    #[test]
    fn accessory_kind_comes_from_the_item_type_in_any_case() {
        assert_eq!(
            AccessoryKind::from_item_type_id("DD3BF334-87F3-40BD-B043-682A57A8DC3A"),
            Some(AccessoryKind::Buddy)
        );
        assert_eq!(AccessoryKind::from_item_type_id("unknown"), None);
    }

    #[test]
    fn store_summary_counts_night_market() {
        let response: StorefrontResponse = serde_json::from_value(serde_json::json!({
            "FeaturedBundle": {
                "Bundle": {
                    "ID": "bundle",
                    "DataAssetID": "asset",
                    "CurrencyID": "vp",
                    "Items": [{
                        "Item": {
                            "ItemTypeID": "skin-type",
                            "ItemID": "a",
                            "Amount": 1
                        },
                        "BasePrice": 1775,
                        "CurrencyID": "vp",
                        "DiscountPercent": 20,
                        "DiscountedPrice": 1420,
                        "IsPromoItem": false
                    }],
                    "DurationRemainingInSeconds": 10
                },
                "Bundles": [],
                "BundleRemainingDurationInSeconds": 20
            },
            "SkinsPanelLayout": {
                "SingleItemOffers": ["a", "b"],
                "SingleItemStoreOffers": [{
                    "OfferID": "a",
                    "IsDirectPurchase": true,
                    "StartDate": "2026-05-25T00:00:00Z",
                    "Cost": {"vp": 1775},
                    "Rewards": [{
                        "ItemTypeID": "skin-type",
                        "ItemID": "a",
                        "Quantity": 1
                    }]
                }],
                "SingleItemOffersRemainingDurationInSeconds": 30
            },
            "BonusStore": {
                "BonusStoreOffers": [{
                    "BonusOfferID": "bonus",
                    "Offer": {
                        "OfferID": "offer",
                        "IsDirectPurchase": true,
                        "StartDate": "2026-05-25T00:00:00Z",
                        "Cost": {"vp": 1775},
                        "Rewards": [{
                            "ItemTypeID": "skin-type",
                            "ItemID": "a",
                            "Quantity": 1
                        }]
                    },
                    "DiscountPercent": 10,
                    "DiscountCosts": {"vp": 1200},
                    "IsSeen": false
                }],
                "BonusStoreRemainingDurationInSeconds": 40
            }
        }))
        .expect("response");

        let catalog = SkinCatalog::from_skins(vec![crate::riot::content::WeaponSkin {
            uuid: "skin-a".to_string(),
            display_name: "Prime Vandal".to_string(),
            display_icon: None,
            content_tier_uuid: None,
            levels: vec![crate::riot::content::WeaponSkinLevel {
                uuid: "a".to_string(),
                display_name: "Prime Vandal Level 1".to_string(),
                display_icon: None,
            }],
            chromas: vec![],
        }]);
        let currencies = CurrencyCatalog::from_currencies(vec![crate::riot::content::Currency {
            uuid: "vp".to_string(),
            display_name: "VALORANT Points".to_string(),
            display_icon: None,
        }]);
        let bundles = BundleCatalog::from_bundles(vec![crate::riot::content::Bundle {
            uuid: "asset".to_string(),
            display_name: "Give Back Bundle".to_string(),
            display_icon: Some("bundle-icon".to_string()),
            display_icon2: None,
            vertical_promo_image: None,
        }]);
        let summary = StoreSummary::from_response(
            response,
            &catalog,
            &bundles,
            &currencies,
            &AccessoryCatalog::default(),
        );

        assert_eq!(
            summary
                .featured_bundles
                .iter()
                .map(StoreBundleDisplay::label)
                .collect::<Vec<_>>(),
            ["Give Back Bundle (1,420 VP), 1 item"]
        );
        assert_eq!(
            summary
                .daily_offers
                .iter()
                .map(StoreOfferDisplay::label)
                .collect::<Vec<_>>(),
            ["Prime Vandal Level 1 (1,775 VP)", "b"]
        );
        assert_eq!(summary.daily_remaining_seconds, 30);
        assert_eq!(summary.bundle_remaining_seconds, 20);
        assert_eq!(summary.night_market_remaining_seconds, Some(40));
        assert_eq!(
            summary
                .night_market_offers
                .iter()
                .map(StoreOfferDisplay::label)
                .collect::<Vec<_>>(),
            ["Prime Vandal Level 1 (1,775 VP -> 1,200 VP), 10% off"]
        );
    }

    #[test]
    fn store_summary_orders_currency_balances() {
        let wallet: WalletResponse = serde_json::from_value(serde_json::json!({
            "Balances": {
                "85ca954a-41f2-ce94-9b45-8ca3dd39a00d": 9000,
                "85ad13f7-3d1b-5128-9eb2-7cd8ee0b5741": 1250,
                "e59aa87c-4cbf-517a-5983-6e81511be9b7": 40
            }
        }))
        .expect("wallet");

        assert_eq!(
            currency_balances_from_wallet(&wallet, &CurrencyCatalog::default())
                .iter()
                .map(|balance| (balance.amount, balance.currency.display_name.as_str()))
                .collect::<Vec<_>>(),
            [(1250, "VP"), (40, "Radianite"), (9000, "Kingdom Credits")]
        );
    }

    #[test]
    fn store_summary_includes_accessory_store_offers() {
        let response: StorefrontResponse = serde_json::from_value(serde_json::json!({
            "FeaturedBundle": {
                "Bundle": {
                    "ID": "bundle",
                    "DataAssetID": "asset",
                    "CurrencyID": "vp",
                    "Items": [],
                    "DurationRemainingInSeconds": 10
                },
                "Bundles": [],
                "BundleRemainingDurationInSeconds": 20
            },
            "SkinsPanelLayout": {
                "SingleItemOffers": [],
                "SingleItemStoreOffers": [],
                "SingleItemOffersRemainingDurationInSeconds": 30
            },
            "AccessoryStore": {
                "AccessoryStoreOffers": [{
                    "ContractID": "contract",
                    "Offer": {
                        "OfferID": "offer",
                        "IsDirectPurchase": true,
                        "StartDate": "2026-05-25T00:00:00Z",
                        "Cost": {"kc": 2500},
                        "Rewards": [{
                            "ItemTypeID": "dd3bf334-87f3-40bd-b043-682a57a8dc3a",
                            "ItemID": "buddy-level",
                            "Quantity": 1
                        }]
                    }
                }],
                "AccessoryStoreRemainingDurationInSeconds": 50,
                "StorefrontID": "storefront"
            }
        }))
        .expect("response");
        let accessories = AccessoryCatalog::from_parts(
            vec![Buddy {
                uuid: "buddy".to_string(),
                display_name: "Penguin Buddy".to_string(),
                display_icon: None,
                levels: vec![BuddyLevel {
                    uuid: "buddy-level".to_string(),
                    display_name: "Penguin Buddy Level 1".to_string(),
                    display_icon: Some("buddy-icon".to_string()),
                }],
            }],
            vec![],
            vec![],
            vec![],
        );

        let summary = StoreSummary::from_response(
            response,
            &SkinCatalog::default(),
            &BundleCatalog::default(),
            &CurrencyCatalog::default(),
            &accessories,
        );

        assert_eq!(summary.accessory_remaining_seconds, Some(50));
        assert_eq!(
            summary
                .accessory_offers
                .iter()
                .map(StoreAccessoryDisplay::label)
                .collect::<Vec<_>>(),
            ["Penguin Buddy Level 1 (2,500 Kingdom Credits)"]
        );
    }

    pub(in crate::ui) fn featured_bundle_json(
        id: &str,
        remaining_seconds: i64,
    ) -> serde_json::Value {
        serde_json::json!({
            "ID": id,
            "DataAssetID": id,
            "CurrencyID": "vp",
            "Items": [],
            "DurationRemainingInSeconds": remaining_seconds
        })
    }

    pub(in crate::ui) fn summary_with_bundles(
        bundles: Vec<serde_json::Value>,
        top_level_seconds: i64,
        loaded_at: iced::time::Instant,
    ) -> StoreSummary {
        let response: StorefrontResponse = serde_json::from_value(serde_json::json!({
            "FeaturedBundle": {
                "Bundle": bundles[0].clone(),
                "Bundles": bundles,
                "BundleRemainingDurationInSeconds": top_level_seconds
            },
            "SkinsPanelLayout": {
                "SingleItemOffers": [],
                "SingleItemStoreOffers": [],
                "SingleItemOffersRemainingDurationInSeconds": 86_400
            }
        }))
        .expect("response");

        StoreSummary::from_response_at(
            response,
            &SkinCatalog::default(),
            &BundleCatalog::default(),
            &CurrencyCatalog::default(),
            &AccessoryCatalog::default(),
            loaded_at,
        )
    }

    #[test]
    fn each_featured_bundle_counts_down_on_its_own() {
        let loaded_at = iced::time::Instant::now();
        let summary = summary_with_bundles(
            vec![
                featured_bundle_json("short", 3_600),
                featured_bundle_json("long", 86_400),
            ],
            86_400,
            loaded_at,
        );
        let later = loaded_at + Duration::from_secs(600);

        let remaining = summary
            .featured_bundles
            .iter()
            .map(|bundle| summary.featured_bundle_remaining_seconds_at(bundle, later))
            .collect::<Vec<_>>();

        assert_eq!(remaining, vec![3_000, 85_800]);
    }

    #[test]
    fn a_featured_bundle_without_its_own_time_uses_the_shared_one() {
        let loaded_at = iced::time::Instant::now();
        let summary = summary_with_bundles(vec![featured_bundle_json("only", 0)], 7_200, loaded_at);

        assert_eq!(
            summary.featured_bundle_remaining_seconds_at(&summary.featured_bundles[0], loaded_at),
            7_200
        );
    }

    #[test]
    fn the_shop_expires_when_any_featured_bundle_does() {
        let loaded_at = iced::time::Instant::now();
        let summary = summary_with_bundles(
            vec![
                featured_bundle_json("short", 60),
                featured_bundle_json("long", 86_400),
            ],
            86_400,
            loaded_at,
        );

        assert!(!summary.is_expired_at(loaded_at + Duration::from_secs(30)));
        assert!(summary.is_expired_at(loaded_at + Duration::from_secs(61)));
    }

    #[test]
    fn store_summary_keeps_distinct_featured_bundle_entries_with_shared_asset() {
        let response: StorefrontResponse = serde_json::from_value(serde_json::json!({
            "FeaturedBundle": {
                "Bundle": {
                    "ID": "bundle-a",
                    "DataAssetID": "asset-a",
                    "CurrencyID": "vp",
                    "Items": [{
                        "Item": {
                            "ItemTypeID": "skin-type",
                            "ItemID": "skin-a",
                            "Amount": 99
                        },
                        "BasePrice": 0,
                        "CurrencyID": "vp",
                        "DiscountPercent": 0,
                        "DiscountedPrice": 0,
                        "IsPromoItem": false
                    }],
                    "DurationRemainingInSeconds": 10
                },
                "Bundles": [
                    {
                        "ID": "bundle-a",
                        "DataAssetID": "asset-a",
                        "CurrencyID": "vp",
                        "Items": [{
                            "Item": {
                                "ItemTypeID": "skin-type",
                                "ItemID": "skin-a",
                                "Amount": 1
                            },
                            "BasePrice": 0,
                            "CurrencyID": "vp",
                            "DiscountPercent": 0,
                            "DiscountedPrice": 0,
                            "IsPromoItem": false
                        }],
                        "DurationRemainingInSeconds": 10
                    },
                    {
                        "ID": "bundle-b",
                        "DataAssetID": "asset-a",
                        "CurrencyID": "vp",
                        "Items": [{
                            "Item": {
                                "ItemTypeID": "skin-type",
                                "ItemID": "skin-b",
                                "Amount": 2
                            },
                            "BasePrice": 0,
                            "CurrencyID": "vp",
                            "DiscountPercent": 0,
                            "DiscountedPrice": 0,
                            "IsPromoItem": false
                        }, {
                            "Item": {
                                "ItemTypeID": "buddy-type",
                                "ItemID": "buddy-b",
                                "Amount": 1
                            },
                            "BasePrice": 0,
                            "CurrencyID": "vp",
                            "DiscountPercent": 0,
                            "DiscountedPrice": 0,
                            "IsPromoItem": false
                        }],
                        "DurationRemainingInSeconds": 10
                    }
                ],
                "BundleRemainingDurationInSeconds": 20
            },
            "SkinsPanelLayout": {
                "SingleItemOffers": [],
                "SingleItemStoreOffers": [],
                "SingleItemOffersRemainingDurationInSeconds": 30
            }
        }))
        .expect("response");
        let bundles = BundleCatalog::from_bundles(vec![crate::riot::content::Bundle {
            uuid: "asset-a".to_string(),
            display_name: "Shared Test Bundle".to_string(),
            display_icon: None,
            display_icon2: None,
            vertical_promo_image: None,
        }]);

        let summary = StoreSummary::from_response(
            response,
            &SkinCatalog::default(),
            &bundles,
            &CurrencyCatalog::default(),
            &AccessoryCatalog::default(),
        );

        assert_eq!(summary.featured_bundles.len(), 2);
        assert!(
            summary
                .featured_bundles
                .iter()
                .all(|bundle| bundle.bundle.display_name == "Shared Test Bundle")
        );
        assert_eq!(
            summary
                .featured_bundles
                .iter()
                .map(StoreBundleDisplay::item_count_label)
                .collect::<Vec<_>>(),
            ["1 item", "2 items"]
        );
    }

    #[test]
    fn store_summary_expires_at_earliest_shop_section_reset() {
        let loaded_at = iced::time::Instant::now();
        let summary = StoreSummary {
            currency_balances: vec![],
            currency_balance_error: None,
            featured_bundles: vec![],
            daily_offers: vec![],
            daily_remaining_seconds: 30,
            bundle_remaining_seconds: 20,
            night_market_remaining_seconds: None,
            loaded_at,
            night_market_offers: vec![],
            accessory_remaining_seconds: None,
            accessory_offers: vec![],
        };

        assert!(!summary.is_expired_at(loaded_at + Duration::from_secs(19)));
        assert!(summary.is_expired_at(loaded_at + Duration::from_secs(20)));
    }

    #[test]
    fn store_summary_expires_when_a_tick_skips_past_the_reset() {
        let loaded_at = iced::time::Instant::now();
        let summary = StoreSummary {
            currency_balances: vec![],
            currency_balance_error: None,
            featured_bundles: vec![],
            daily_offers: vec![],
            daily_remaining_seconds: 30,
            bundle_remaining_seconds: 20,
            night_market_remaining_seconds: Some(10),
            loaded_at,
            night_market_offers: vec![],
            accessory_remaining_seconds: None,
            accessory_offers: vec![],
        };
        let late = loaded_at + Duration::from_secs(45);

        assert!(summary.is_expired_at(late));
        assert_eq!(summary.night_market_remaining_seconds_at(late), 0);
    }

    #[test]
    fn store_summary_ignores_sections_the_server_reports_as_zero() {
        let loaded_at = iced::time::Instant::now();
        let summary = StoreSummary {
            currency_balances: vec![],
            currency_balance_error: None,
            featured_bundles: vec![],
            daily_offers: vec![],
            daily_remaining_seconds: 30,
            bundle_remaining_seconds: 0,
            night_market_remaining_seconds: Some(0),
            loaded_at,
            night_market_offers: vec![],
            accessory_remaining_seconds: Some(-5),
            accessory_offers: vec![],
        };

        assert!(!summary.is_expired_at(loaded_at));
        assert!(!summary.is_expired_at(loaded_at + Duration::from_secs(29)));
        assert!(summary.is_expired_at(loaded_at + Duration::from_secs(30)));
        assert_eq!(summary.accessory_remaining_seconds_at(loaded_at), 0);
    }

    #[test]
    fn format_whole_number_groups_thousands() {
        assert_eq!(format_whole_number(0), "0");
        assert_eq!(format_whole_number(1000), "1,000");
        assert_eq!(format_whole_number(-1250000), "-1,250,000");
    }

    pub(in crate::ui) fn priced_bundle_json(
        base_cost: Option<i64>,
        discounted_cost: Option<i64>,
        items: serde_json::Value,
    ) -> serde_json::Value {
        let mut bundle = featured_bundle_json("bundle", 3_600);
        bundle["Items"] = items;
        if let Some(cost) = base_cost {
            bundle["TotalBaseCost"] = serde_json::json!({ "vp": cost });
        }
        if let Some(cost) = discounted_cost {
            bundle["TotalDiscountedCost"] = serde_json::json!({ "vp": cost });
        }
        bundle
    }

    pub(in crate::ui) fn bundle_item_json(
        base_price: i64,
        discount_percent: i64,
        discounted_price: i64,
    ) -> serde_json::Value {
        serde_json::json!({
            "Item": { "ItemTypeID": "skin", "ItemID": "item", "Amount": 1 },
            "BasePrice": base_price,
            "CurrencyID": "vp",
            "DiscountPercent": discount_percent,
            "DiscountedPrice": discounted_price,
            "IsPromoItem": false
        })
    }

    #[test]
    fn offer_prices_use_thousands_separators() {
        let summary = summary_with_bundles(
            vec![priced_bundle_json(
                Some(7_100),
                Some(7_100),
                serde_json::json!([]),
            )],
            3_600,
            iced::time::Instant::now(),
        );

        let price = summary.featured_bundles[0].price.as_ref().expect("price");

        assert!(price.label().starts_with("7,100 "), "{}", price.label());
    }

    #[test]
    fn a_discounted_bundle_shows_its_original_price_and_discount() {
        let summary = summary_with_bundles(
            vec![priced_bundle_json(
                Some(8_000),
                Some(6_000),
                serde_json::json!([]),
            )],
            3_600,
            iced::time::Instant::now(),
        );
        let bundle = &summary.featured_bundles[0];

        assert_eq!(bundle.price.as_ref().map(|price| price.amount), Some(6_000));
        assert_eq!(
            bundle.original_price.as_ref().map(|price| price.amount),
            Some(8_000)
        );
        assert_eq!(bundle.discount_percent, 25);
    }

    #[test]
    fn a_bundle_at_full_price_shows_no_discount() {
        let summary = summary_with_bundles(
            vec![priced_bundle_json(
                Some(8_000),
                Some(8_000),
                serde_json::json!([]),
            )],
            3_600,
            iced::time::Instant::now(),
        );
        let bundle = &summary.featured_bundles[0];

        assert_eq!(bundle.original_price, None);
        assert_eq!(bundle.discount_percent, 0);
    }

    #[test]
    fn a_bundles_items_keep_their_own_prices_and_say_what_they_are() {
        let title = serde_json::json!({
            "Item": {
                "ItemTypeID": "de7caa6b-adf7-4588-bbd1-143831e786c6",
                "ItemID": "title",
                "Amount": 1
            },
            "BasePrice": 0,
            "CurrencyID": "vp",
            "DiscountPercent": 0,
            "DiscountedPrice": 0,
            "IsPromoItem": false
        });
        let summary = summary_with_bundles(
            vec![priced_bundle_json(
                Some(2_175),
                Some(1_740),
                serde_json::json!([bundle_item_json(2_175, 20, 1_740), title]),
            )],
            3_600,
            iced::time::Instant::now(),
        );
        let items = &summary.featured_bundles[0].items;

        assert!(matches!(items[0].item, BundleItem::Skin(_)));
        assert_eq!(
            items[0].price.as_ref().map(|price| price.amount),
            Some(2_175)
        );
        assert!(matches!(
            items[1].item,
            BundleItem::Accessory {
                kind: Some(AccessoryKind::Title),
                ..
            }
        ));
        // A title only comes with the bundle.
        assert_eq!(items[1].price, None);
    }

    #[test]
    fn a_free_bundle_item_is_not_counted_at_full_price() {
        let summary = summary_with_bundles(
            vec![priced_bundle_json(
                None,
                None,
                serde_json::json!([
                    bundle_item_json(1_000, 100, 0),
                    bundle_item_json(500, 0, 500)
                ]),
            )],
            3_600,
            iced::time::Instant::now(),
        );

        assert_eq!(
            summary.featured_bundles[0]
                .price
                .as_ref()
                .map(|price| price.amount),
            Some(500)
        );
    }

    #[test]
    fn rarity_ranks_match_the_game() {
        use super::rarity_rank;

        let ranks = [
            "Select Edition",
            "Deluxe Edition",
            "Premium Edition",
            "Exclusive Edition",
            "Ultra Edition",
        ]
        .map(rarity_rank);

        assert!(
            ranks.is_sorted_by(|lower, higher| lower < higher),
            "{ranks:?}"
        );
    }

    #[test]
    fn rarity_colors_match_the_game() {
        use super::RarityTier;

        assert_eq!(RarityTier::Select.highlight_rgb(), [0x5a, 0x9f, 0xe2]);
        assert_eq!(RarityTier::Deluxe.highlight_rgb(), [0x00, 0x95, 0x87]);
        assert_eq!(RarityTier::Premium.highlight_rgb(), [0xd1, 0x54, 0x8d]);
        assert_eq!(RarityTier::Exclusive.highlight_rgb(), [0xf5, 0x95, 0x5b]);
        assert_eq!(RarityTier::Ultra.highlight_rgb(), [0xfa, 0xd6, 0x63]);
    }
}
