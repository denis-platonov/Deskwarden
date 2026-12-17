//! That an authenticator seed is wiped from memory, measured.
//!
//! `otpauth` itself lives in `deskwarden-core`. These two tests stay here
//! because the instrument does: the allocator watch is the app's test build's
//! `#[global_allocator]`, in `login_ui`, and a crate cannot borrow another's.

#[cfg(test)]
mod tests {
    use crate::otpauth::{to_uri, Algorithm, OtpAuth};
    use zeroize::Zeroizing;

    /// **The seed does not reach the allocator in the clear** when an
    /// [`OtpAuth`] is dropped, or when the URI built from one is.
    ///
    /// Uses `login_ui`'s allocator-watch harness, the instrument that pins
    /// `LoginForm`'s and `Plan`'s drops. The positive control is asserted
    /// **first**, so a negative reading below means the wipe worked rather
    /// than that the instrument is deaf -- a zeroization test that could not
    /// fail has shipped in this crate before.
    ///
    /// **The honest gap.** The harness scans for one fixed needle, `PROBE`,
    /// and `PROBE` is not valid base32 -- so `parse_otpauth` cannot be armed
    /// with it: the seed it would have to carry is refused by
    /// its `normalise_secret` before any of the intermediates exist. What is
    /// measured here is the two places a seed is *copied*: the struct that
    /// holds it and [`to_uri`], which is the one that writes it to the vault.
    /// `parse_otpauth`'s own intermediates are `Zeroizing` at exact capacity
    /// by inspection and are **not** covered by this instrument.
    #[test]
    fn a_dropped_otpauth_does_not_release_the_seed_in_the_clear() {
        use crate::login_ui::password_lifetime_tests::{plaintext_reached_the_allocator, PROBE};

        // Positive control, first: a bare `String` of the probe, dropped
        // without a wipe, IS seen.
        let bare = String::from_utf8(PROBE.as_bytes().to_vec()).expect("PROBE is UTF-8");
        assert!(
            plaintext_reached_the_allocator(move || drop(bare)),
            "the allocator watch is not seeing an unwiped drop"
        );

        let built = OtpAuth {
            issuer: Some("Git Host".to_string()),
            account: Some("anovak".to_string()),
            secret: Zeroizing::new(PROBE.to_string()),
            algorithm: Algorithm::Sha256,
            digits: 6,
            period: 30,
        };
        assert!(
            !plaintext_reached_the_allocator(move || drop(built)),
            "a dropped OtpAuth released the seed in the clear"
        );
    }

    /// **`to_uri` does not leave an un-wiped copy of the seed behind**, which
    /// it would the moment its buffer grew.
    ///
    /// This is the test with teeth: `Zeroizing<String>` wipes the buffer it is
    /// **holding**, and a `String` that re-allocates has already handed its
    /// previous buffer -- seed and all -- back to the allocator. The
    /// `with_capacity` in [`to_uri`] is what stops that, and the second
    /// control below is a deliberately leaky rendering that proves it.
    #[test]
    fn to_uri_does_not_release_the_seed_through_a_reallocation() {
        use crate::login_ui::password_lifetime_tests::{plaintext_reached_the_allocator, PROBE};

        // Positive control, first, as the house rule requires.
        let bare = String::from_utf8(PROBE.as_bytes().to_vec()).expect("PROBE is UTF-8");
        assert!(
            plaintext_reached_the_allocator(move || drop(bare)),
            "the allocator watch is not seeing an unwiped drop"
        );

        let plan = OtpAuth {
            issuer: Some("Git Host".to_string()),
            account: Some("anovak".to_string()),
            secret: Zeroizing::new(PROBE.to_string()),
            algorithm: Algorithm::Sha256,
            digits: 8,
            period: 60,
        };

        // Control that this measures anything at all: the rendered URI really
        // does contain the seed. Read OUTSIDE the armed window.
        {
            let uri = to_uri(&plan);
            assert!(uri.contains(PROBE), "to_uri did not write the seed, so the test is vacuous");
        }

        {
            let plan = plan.clone();
            assert!(
                !plaintext_reached_the_allocator(move || drop(to_uri(&plan))),
                "to_uri released the seed in the clear -- a re-allocation leaves the old \
                 buffer, contents and all, with the allocator, and `Zeroizing` cannot reach it"
            );
        }

        // **And the negative control on the mechanism**: the same rendering
        // done into a `String::new()` that grows IS seen. Without this, the
        // assertion above would pass just as happily on a `to_uri` that never
        // needed a re-allocation for an unrelated reason, and the
        // `with_capacity` it is testing could be deleted with the suite green.
        let leaky = plan.clone();
        assert!(
            plaintext_reached_the_allocator(move || {
                let mut grown = Zeroizing::new(String::new());
                grown.push_str("otpauth://");
                grown.push_str("totp/anovak?secret=");
                grown.push_str(&leaky.secret);
                grown.push_str("&period=60");
                drop(grown);
            }),
            "control: a rendering that re-allocates was NOT seen, so this instrument cannot \
             tell a capacity-disciplined build from a growing one and the test above is empty"
        );

        drop(plan);
    }
}
