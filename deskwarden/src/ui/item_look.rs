//! What an item's tile shows: its website's picture, its bank, its card
//! network, the colour somebody chose, or its initials. The list, the detail
//! header and both apps ask here.

use eframe::egui::TextureHandle;

use crate::card_brand::{brand_for_number, CardBrand};
use crate::kit::avatar;
use crate::kit::logos::{Bank, Mark, Net};
use crate::vault_bridge::{ItemKind, VaultItem};

/// **The last four digits of a card's number, and the ONE place they are
/// worked out.**
///
/// Both the row's `(*4545)` suffix ([`card_number_suffix`]) and the search
/// arm in [`matches_filter`] read this. They are deliberately not two
/// extractions: a card findable by digits it does not display, or displaying
/// digits that do not find it, is a disagreement no user could diagnose and
/// nothing but a third test comparing the two could catch. One function, and
/// the two behaviours are the same fact by construction.
///
/// **Keyed on [`ItemKind`], not on the presence of a number.** A login whose
/// name is `4545` is not a card and grows neither a suffix nor a digit match.
///
/// **Fewer than four digits stored gives `None`, not a partial.** The rule is
/// `docs/superpowers/specs/2026-08-17-card-art-design.md` §4's, quoted
/// straight: revealing "the last four" of a six-digit fragment discloses a
/// larger fraction of it than the last four of a real number does, and a
/// partial number is a data-entry state rather than a card.
///
/// **Non-digits are skipped** -- a number the user typed as `4242 4242 4242
/// 4242` or with dashes has the same last four as one typed bare.
///
/// The full number is never materialised into a plain `String`. It lives in a
/// `Zeroizing` on the item, and this walks its `chars` twice rather than
/// collecting them, so the only copy this function makes is of the four
/// digits it answers with -- which are the digits already painted on the row.
pub fn card_last_four(item: &VaultItem) -> Option<String> {
    if ItemKind::of(item) != ItemKind::Card {
        return None;
    }
    let number = item.card.as_ref()?.number.as_ref()?;
    let digits = || number.chars().filter(char::is_ascii_digit);
    let count = digits().count();
    if count < 4 {
        return None;
    }
    Some(digits().skip(count - 4).collect())
}

/// The network whose badge belongs on `item`'s tile, or `None` when this app
/// cannot name one.
///
/// **The stored `brand` is the authority, read case-insensitively** -- the
/// vault carries both `"Visa"` and `"visa"`, and it is the field every other
/// Bitwarden client writes and the only one a user can correct by hand.
///
/// **The number is the fallback, not the override.** A card saved by another
/// client with no `brand` at all still reads as what it is, but a hand-picked
/// brand is never second-guessed by the digits -- the same rule the edit
/// form's "a hand-picked brand survives a later edit to the number" holds.
///
/// **Only the leading digits leave the `Zeroizing`.** The longest prefix rule
/// in [`brand_for_number`] is four digits long, so eight is already more than
/// the decision can use; the rest of the number is never copied into a plain
/// `String` here. Those leading digits are the card's issuer prefix, which is
/// what the badge then paints in public anyway.
pub fn card_network(item: &VaultItem) -> Option<CardBrand> {
    if ItemKind::of(item) != ItemKind::Card {
        return None;
    }
    let card = item.card.as_ref()?;
    // A brand that is stored answers on its own, whether or not this app can
    // name it. Naming it draws the badge; failing to draws NOTHING, per the
    // design spec: a card the user has labelled "Ledger Coin" is not secretly
    // a Visa because its digits start with a 4, and a placeholder badge on an
    // item the user already knows the identity of is noise. The number is
    // consulted only where the brand is genuinely absent.
    if let Some(brand) = card.brand.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
        return CardBrand::from_canonical(brand);
    }
    let prefix: String =
        card.number.as_ref()?.chars().filter(char::is_ascii_digit).take(8).collect();
    brand_for_number(&prefix)
}

/// The network mark a card shows (design 1e): [`card_network`]'s answer as a
/// [`Net`], with **Mir added**. Mir is not one of Bitwarden's ten brands, so
/// it can be read only off the digits: a card with no stored brand, or the
/// brand "Other" (which says "not one of the ten"), and a Mir number is a Mir.
/// A card whose stored brand names another network keeps it.
pub fn card_net(item: &VaultItem) -> Option<Net> {
    if ItemKind::of(item) != ItemKind::Card {
        return None;
    }
    let card = item.card.as_ref()?;
    let prefix = || -> String {
        card.number.as_ref().map(|n| n.chars().filter(char::is_ascii_digit).take(8).collect()).unwrap_or_default()
    };
    match card.brand.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
        None => Net::for_number(&prefix()),
        Some(stored) => match CardBrand::from_canonical(stored) {
            Some(CardBrand::Other) => Net::for_number(&prefix()).filter(|n| *n == Net::Mir),
            Some(brand) => Net::from_brand(brand),
            None => None,
        },
    }
}

/// The bank an item is for (design 1e): a card's `deskwarden:bank-domain`, or
/// a login's website, when either is one of the banks that have a mark.
pub fn item_bank(item: &VaultItem) -> Option<Bank> {
    crate::favicon::icon_domain_for(item).as_deref().and_then(Bank::for_domain)
}

/// A row's initials (spec 3.2): two words give their first letters, one word
/// its first two, nothing a `?`; upper-cased. Only letters and digits count:
/// `Windows (OMF)` is `WO`, and a word of symbols alone is no word. A mark
/// inside a word doesn't split it, so `O'Reilly Media` is `OM`.
pub fn initials(name: &str) -> String {
    let mut words = name
        .split_whitespace()
        .map(|w| w.chars().filter(|c| c.is_alphanumeric()))
        .filter(|w| w.clone().next().is_some());
    let text: String = match (words.next(), words.next()) {
        (Some(a), Some(b)) => a.take(1).chain(b.take(1)).collect(),
        (Some(a), None) => a.take(2).collect(),
        _ => "?".to_string(),
    };
    text.to_uppercase()
}

/// What a row's 44pt tile shows: the website's own icon, else the app's mark
/// for a bank it knows, else a card's network tile, else initials on the
/// name's colour. The same order as `detail::bank_look`, so one bank wears one
/// icon in the list, the header, the card face and the bank list.
pub fn row_look(item: &VaultItem, icon: Option<&TextureHandle>) -> avatar::Look {
    // Spec B 1.2: a chosen colour wins over everything automatic -- the
    // card's network tile and the website's icon -- as it does in the editor.
    if let Some((bg, fg)) = crate::item_icon::chosen_colours(item) {
        return avatar::Look::Initials { text: initials(&item.name), bg, fg };
    }
    // Design 1e: a bank is the main badge and the card's network a chip on
    // it; with no bank the network is the badge.
    let net = card_net(item);
    if let Some(texture) = icon {
        match net {
            None => return avatar::Look::Favicon(texture.clone()),
            // A card with a bank; one without keeps its network's tile.
            Some(_) if crate::favicon::icon_domain_for(item).is_some() => {
                return avatar::Look::BankIcon { texture: texture.clone(), chip: net };
            }
            Some(_) => {}
        }
    }
    // The stand-in until the bank's own icon has loaded, or when it has none.
    if let Some(bank) = item_bank(item) {
        return avatar::Look::Brand { mark: Mark::Bank(bank), chip: net };
    }
    if let Some(net) = net {
        return avatar::Look::Brand { mark: Mark::Net(net), chip: None };
    }
    let (bg, fg) = avatar::initials_colours(&item.name);
    avatar::Look::Initials { text: initials(&item.name), bg, fg }
}

#[cfg(test)]
mod tests {
    use super::initials;

    #[test]
    fn a_rows_initials_are_letters_and_digits_only() {
        for (name, tile) in [
            ("Windows (OMF)", "WO"),
            ("Vantage VPN", "VV"),
            ("Ledgerline", "LE"),
            ("booking.com", "BO"),
            ("Remote \u{2014} Bastion", "RB"),
            ("[work] mail", "WM"),
            ("O'Reilly Media", "OM"),
            ("a.novak", "AN"),
            ("#1 bank", "1B"),
            ("(x)", "X"),
            ("\u{41f}\u{43e}\u{447}\u{442}\u{430} (\u{434}\u{43e}\u{43c})", "\u{41f}\u{414}"),
            ("***", "?"),
            ("  ", "?"),
        ] {
            assert_eq!(initials(name), tile, "{name:?}");
        }
    }
}
