use super::*;

#[test]
fn selecting_requires_an_explicit_expected_picture() {
    assert!(serde_json::from_value::<SelectAvatar>(json!({"avatarAsset": "target"})).is_err());
    assert!(
        serde_json::from_value::<SelectAvatar>(
            json!({"avatarAsset": "target", "expectedAvatarAsset": null})
        )
        .is_ok()
    );
    assert!(
        serde_json::from_value::<SelectAvatar>(
            json!({"avatarAsset": "target", "expectedAvatarAsset": "current"})
        )
        .is_ok()
    );
}

fn gif(width: u16, height: u16) -> Vec<u8> {
    let mut bytes = b"GIF89a".to_vec();
    bytes.extend(width.to_le_bytes());
    bytes.extend(height.to_le_bytes());
    bytes.extend([0xf7, 0, 0]);
    bytes
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 6, 0, 0, 0]);
    bytes
}

fn webp(chunk: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut bytes = b"RIFF\0\0\0\0WEBP".to_vec();
    bytes.extend(chunk);
    bytes.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
    bytes.extend(data);
    bytes
}

/// A JPEG whose frame header sits behind a large APP1 (EXIF) segment.
fn jpeg(width: u16, height: u16, exif: usize) -> Vec<u8> {
    let mut bytes = vec![0xff, 0xd8, 0xff, 0xe1];
    bytes.extend(u16::try_from(exif + 2).unwrap().to_be_bytes());
    bytes.resize(bytes.len() + exif, 0);
    // Fill bytes before a marker are legal.
    bytes.extend([0xff, 0xff, 0xc4, 0x00, 0x04, 0, 0]);
    bytes.extend([0xff, 0xc2, 0x00, 0x11, 8]);
    bytes.extend(height.to_be_bytes());
    bytes.extend(width.to_be_bytes());
    bytes.extend([3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1]);
    bytes
}

#[test]
fn dimensions_come_from_the_stored_bytes() {
    assert_eq!(dimensions("image/gif", &gif(480, 270)), Some((480, 270)));
    assert_eq!(dimensions("image/png", &png(512, 512)), Some((512, 512)));
    assert_eq!(
        dimensions("image/jpeg", &jpeg(640, 480, 20_000)),
        Some((640, 480))
    );
    // Lossy, lossless and extended WebP.
    let mut lossy = vec![0, 0, 0, 0x9d, 0x01, 0x2a];
    lossy.extend(300u16.to_le_bytes());
    lossy.extend((200u16 | 0x4000).to_le_bytes());
    assert_eq!(
        dimensions("image/webp", &webp(b"VP8 ", &lossy)),
        Some((300, 200))
    );
    let bits: u32 = (512 - 1) | ((256 - 1) << 14);
    let mut lossless = vec![0x2f];
    lossless.extend(bits.to_le_bytes());
    assert_eq!(
        dimensions("image/webp", &webp(b"VP8L", &lossless)),
        Some((512, 256))
    );
    let mut extended = vec![0x10, 0, 0, 0];
    extended.extend(&(1023u32).to_le_bytes()[..3]);
    extended.extend(&(99u32).to_le_bytes()[..3]);
    assert_eq!(
        dimensions("image/webp", &webp(b"VP8X", &extended)),
        Some((1024, 100))
    );
}

#[test]
fn unreadable_or_mislabelled_pictures_have_no_dimensions() {
    assert_eq!(dimensions("image/png", &gif(10, 10)), None);
    assert_eq!(dimensions("image/gif", b"GIF89a\x01"), None);
    assert_eq!(
        dimensions("image/jpeg", &[0xff, 0xd8, 0xff, 0xda, 0, 2]),
        None
    );
    // A frame header beyond the bytes read cannot be trusted.
    let far = jpeg(64, 64, 60_000);
    assert_eq!(dimensions("image/jpeg", &far[..1024]), None);
    assert_eq!(dimensions("image/svg+xml", b"<svg"), None);
    assert_eq!(dimensions("image/webp", &webp(b"ALPH", &[0; 16])), None);
}

#[test]
fn stored_pictures_must_fit_1024_pixels() {
    assert!(fits(Purpose::Avatar, "image/gif", &gif(1024, 1024)));
    assert!(!fits(Purpose::Avatar, "image/gif", &gif(1025, 10)));
    assert!(!fits(Purpose::Avatar, "image/gif", &gif(0, 10)));
    assert!(!fits(Purpose::Avatar, "image/png", &png(10, 4000)));
}

#[test]
fn emoji_have_their_own_smaller_limits() {
    let limit = crate::emojis::MAX_BYTES;
    assert!(fits(Purpose::Emoji, "image/gif", &gif(256, 128)));
    assert!(!fits(Purpose::Emoji, "image/gif", &gif(257, 128)));
    // An animation big enough for a profile picture is too big for an emoji.
    assert!(accepts(Purpose::Emoji, "image/gif", &gif(128, 128), limit));
    assert!(!accepts(
        Purpose::Emoji,
        "image/gif",
        &gif(128, 128),
        limit + 1
    ));
    assert!(accepts(
        Purpose::Avatar,
        "image/gif",
        &gif(128, 128),
        limit + 1
    ));
    assert!(check_reservation(Purpose::Emoji, "image/png", limit, Some(128), Some(128)).is_ok());
    let error = check_reservation(Purpose::Emoji, "image/png", limit + 1, Some(128), Some(128));
    assert_eq!(error.unwrap_err().code, Some("picture_too_large"));
    assert!(check_reservation(Purpose::Emoji, "image/png", 10, Some(512), Some(512)).is_err());
}

/// An APNG's leading chunks: IHDR, then `before` ahead of the first IDAT.
fn apng(before: &[&[u8; 4]]) -> Vec<u8> {
    let mut bytes = png(64, 64);
    bytes.extend([0; 4]); // IHDR CRC
    for chunk in before.iter().copied().chain([b"IDAT"]) {
        let data = if chunk == b"acTL" { 8 } else { 3 };
        bytes.extend(u32::try_from(data).unwrap().to_be_bytes());
        bytes.extend(chunk);
        bytes.extend(vec![0; data + 4]);
    }
    bytes
}

#[test]
fn only_animations_use_the_animated_size_limit() {
    let mut flags = vec![0x02, 0, 0, 0];
    flags.extend([63, 0, 0, 63, 0, 0]);
    let animated_webp = webp(b"VP8X", &flags);
    flags[0] = 0x10; // alpha only
    let still_webp = webp(b"VP8X", &flags);
    assert!(animated("image/webp", &animated_webp));
    assert!(!animated("image/webp", &still_webp));
    assert!(animated("image/png", &apng(&[b"gAMA", b"acTL"])));
    // acTL after the first IDAT is not an APNG; neither is a plain PNG.
    let mut late = apng(&[b"gAMA"]);
    late.extend(apng(&[b"acTL"])[33..].iter());
    assert!(!animated("image/png", &late));
    assert!(!animated("image/png", &png(64, 64)));
    assert!(!animated("image/gif", &gif(64, 64)));

    assert!(accepts(
        Purpose::Avatar,
        "image/webp",
        &animated_webp,
        ANIMATED_MAX_BYTES
    ));
    assert!(accepts(
        Purpose::Avatar,
        "image/png",
        &apng(&[b"acTL"]),
        ANIMATED_MAX_BYTES
    ));
    assert!(accepts(
        Purpose::Avatar,
        "image/gif",
        &gif(64, 64),
        ANIMATED_MAX_BYTES
    ));
    assert!(accepts(
        Purpose::Avatar,
        "image/webp",
        &still_webp,
        STILL_MAX_BYTES
    ));
    assert!(accepts(
        Purpose::Avatar,
        "image/png",
        &png(64, 64),
        STILL_MAX_BYTES
    ));
    assert!(!accepts(
        Purpose::Avatar,
        "image/webp",
        &still_webp,
        STILL_MAX_BYTES + 1
    ));
    assert!(!accepts(
        Purpose::Avatar,
        "image/png",
        &png(64, 64),
        STILL_MAX_BYTES + 1
    ));
    assert!(!accepts(
        Purpose::Avatar,
        "image/webp",
        &animated_webp,
        ANIMATED_MAX_BYTES + 1
    ));
}

#[test]
fn reservations_check_type_size_and_dimensions() {
    assert!(
        check_reservation(
            Purpose::Avatar,
            "image/webp",
            STILL_MAX_BYTES,
            Some(512),
            Some(512)
        )
        .is_ok()
    );
    assert!(
        check_reservation(
            Purpose::Avatar,
            "image/gif",
            ANIMATED_MAX_BYTES,
            Some(480),
            Some(480)
        )
        .is_ok()
    );
    let code = |result: Result<(), ApiError>| result.unwrap_err().code;
    assert_eq!(
        code(check_reservation(
            Purpose::Avatar,
            "image/avif",
            10,
            Some(1),
            Some(1)
        )),
        Some("picture_type")
    );
    assert_eq!(
        code(check_reservation(
            Purpose::Avatar,
            "image/svg+xml",
            10,
            Some(1),
            Some(1)
        )),
        Some("picture_type")
    );
    assert!(
        check_reservation(
            Purpose::Avatar,
            "image/png",
            ANIMATED_MAX_BYTES,
            Some(1),
            Some(1)
        )
        .is_ok()
    );
    assert_eq!(
        code(check_reservation(
            Purpose::Avatar,
            "image/jpeg",
            STILL_MAX_BYTES + 1,
            Some(1),
            Some(1)
        )),
        Some("picture_too_large")
    );
    assert_eq!(
        code(check_reservation(
            Purpose::Avatar,
            "image/webp",
            ANIMATED_MAX_BYTES + 1,
            Some(1),
            Some(1)
        )),
        Some("picture_too_large")
    );
    assert_eq!(
        code(check_reservation(
            Purpose::Avatar,
            "image/gif",
            ANIMATED_MAX_BYTES + 1,
            Some(1),
            Some(1)
        )),
        Some("picture_too_large")
    );
    for (width, height) in [(None, Some(1)), (Some(1025), Some(1)), (Some(0), Some(1))] {
        assert_eq!(
            check_reservation(Purpose::Avatar, "image/png", 10, width, height)
                .unwrap_err()
                .status,
            StatusCode::BAD_REQUEST
        );
    }
}

#[test]
fn purposes_parse_from_the_wire_and_the_database() {
    assert_eq!(Purpose::parse(None).unwrap(), Purpose::Attachment);
    assert_eq!(Purpose::parse(Some("avatar")).unwrap(), Purpose::Avatar);
    assert_eq!(
        Purpose::parse(Some("spaceIcon")).unwrap(),
        Purpose::SpaceIcon
    );
    assert!(Purpose::parse(Some("space_icon")).is_err());
    for purpose in [Purpose::Attachment, Purpose::Avatar, Purpose::SpaceIcon] {
        assert_eq!(Purpose::from_column(purpose.column()), purpose);
    }
}

#[test]
fn signing_adds_urls_beside_picture_ids_everywhere_and_never_for_attachment_ids() {
    let signer = CdnSigner::new("https://cdn.test".into(), vec![7; 32]);
    let picture = "a".repeat(ID_LENGTH);
    let attachment = "b".repeat(16);
    let mut value = json!({
        "account": {"id": "me", "avatarId": 3, "avatarAsset": picture},
        "members": [
            {"id": "x", "avatarId": 1, "avatarAsset": attachment, "avatarUrl": "https://stale"},
            {"id": "y", "avatarId": 2, "avatarAsset": null},
        ],
        "space": {"id": "s", "iconAsset": picture},
        "other": {"iconUrl": "https://stale"},
        "reactions": [{"emoji": "custom:x", "custom": {"emojiAsset": picture}}],
    });
    sign(&mut value, &signer, 1_700_000_000);
    assert_eq!(
        value["account"]["avatarUrl"],
        json!(signer.url(&original_key(&picture), 1_700_000_000))
    );
    assert_eq!(
        value["space"]["iconUrl"],
        json!(signer.url(&original_key(&picture), 1_700_000_000))
    );
    assert_eq!(
        value["reactions"][0]["custom"]["emojiUrl"],
        json!(signer.url(&original_key(&picture), 1_700_000_000))
    );
    assert!(value["members"][0].get("avatarUrl").is_none());
    assert!(value["members"][1].get("avatarAsset").is_none());
    assert!(value["other"].get("iconUrl").is_none());
    assert!(
        value["account"]["avatarUrl"]
            .as_str()
            .unwrap()
            .starts_with("https://cdn.test/assets/")
    );
}

#[test]
fn only_responses_mentioning_pictures_are_parsed() {
    assert!(mentioned(br#"{"avatarAsset":"x"}"#));
    assert!(mentioned(br#"[{"iconAsset":null}]"#));
    assert!(mentioned(br#"{"custom":{"emojiAsset":"x"}}"#));
    assert!(!mentioned(br#"{"avatarId":4,"text":"my avatarAsset"}"#));
    // A prefilter: quoted look-alikes in text are parsed, then left alone.
    assert!(mentioned(br#"{"text":""avatarAsset""}"#));
}

#[test]
fn people_are_found_by_account_id_wherever_they_are_nested() {
    let message = json!({
        "author": {"id": "u1", "name": "A", "avatarId": 1, "avatarAsset": "stale"},
        "thread": {"participants": [{"id": "u2", "avatarId": 2}]},
        "replyTo": {"author": {"id": "u3", "avatarId": null}},
        "forward": {"message": {"author": {"id": "u1", "avatarId": 1}}},
        "content": {"attachments": [{"id": "file", "kind": "image"}]},
    });
    let mut found = Vec::new();
    people(&message, &mut |id| found.push(id.to_owned()));
    found.sort();
    assert_eq!(found, ["u1", "u1", "u2", "u3"]);

    let mut message = message;
    let pictures = People::from([(
        "u2".to_owned(),
        Current {
            asset: Some("p2".to_owned()),
            admin: false,
        },
    )]);
    set_pictures(&mut message, &pictures);
    assert!(message["author"].get("avatarAsset").is_none());
    assert_eq!(message["thread"]["participants"][0]["avatarAsset"], "p2");
    assert!(message["replyTo"]["author"].get("avatarAsset").is_none());
    assert!(
        message["content"]["attachments"][0]
            .get("avatarAsset")
            .is_none()
    );
}

#[test]
fn message_authors_show_their_current_admin_badge() {
    // A team member's message stored before they joined, a stale badge from
    // someone who left, a guest and a member list entry.
    let mut values = [
        json!({"author": {"id": "team", "name": "Jose", "isGuest": false, "avatarId": 1},
               "replyTo": {"author": {"id": "former", "name": "Ex", "isGuest": false, "avatarId": 2, "admin": true}}}),
        json!({"author": {"id": "team", "name": "Guest", "isGuest": true, "avatarId": 3}}),
        json!({"members": [{"id": "team", "username": "jose", "avatarId": 1, "admin": false}]}),
    ];
    let people = People::from([
        (
            "team".to_owned(),
            Current {
                asset: None,
                admin: true,
            },
        ),
        ("former".to_owned(), Current::default()),
    ]);
    apply_people(&mut values, &people);
    assert_eq!(values[0]["author"]["admin"], true);
    assert!(values[0]["replyTo"]["author"].get("admin").is_none());
    assert!(values[1]["author"].get("admin").is_none());
    assert_eq!(values[2]["members"][0]["admin"], false);
}

#[tokio::test]
async fn handler_signing_matches_the_middleware_byte_for_byte() {
    // `signed_json` replaces `sign_picture_urls` for hot pages: the middleware
    // signs only bodies that mention a picture key, after reparsing them.
    let signer = CdnSigner::new("https://cdn.test".into(), vec![7; 32]);
    let picture = "a".repeat(ID_LENGTH);
    let middleware = |value: &Value| {
        let bytes = serde_json::to_vec(value).unwrap();
        let mut parsed: Value = serde_json::from_slice(&bytes).unwrap();
        if mentioned(&bytes) && sign(&mut parsed, &signer, chrono::Utc::now().timestamp()) {
            parsed.to_string().into_bytes()
        } else {
            bytes
        }
    };
    for value in [
        json!({"members": [{"id": "x", "avatarId": 1, "avatarAsset": picture}, {"id": "y", "avatarAsset": null}],
               "embed": {"iconUrl": "https://site.test/icon.png"}, "seq": "9007199254740993", "count": -3}),
        // No picture key: a stray `iconUrl` stays, as the middleware leaves it.
        json!({"embed": {"iconUrl": "https://site.test/icon.png"}, "text": "avatarAsset"}),
    ] {
        let response = signed_json(value.clone(), Some(&signer));
        assert!(response.extensions().get::<Signed>().is_some());
        assert_eq!(
            response.headers()[axum::http::header::CONTENT_TYPE],
            "application/json"
        );
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(body.as_ref(), middleware(&value).as_slice());
    }
}

#[test]
fn known_author_pictures_match_the_lookup_and_defer_to_it_for_others() {
    let picture = "a".repeat(ID_LENGTH);
    let author = json!({"id": "me", "avatarId": 3});
    let mut message = json!({"author": author, "thread": {"participants": [author]}});
    let current = |asset: Option<&str>| Current {
        asset: asset.map(str::to_owned),
        admin: false,
    };
    assert!(enrich_known(&mut message, "me", current(Some(&picture))));
    assert_eq!(message["author"]["avatarAsset"], picture.as_str());
    assert_eq!(
        message["thread"]["participants"][0]["avatarAsset"],
        picture.as_str()
    );
    assert!(enrich_known(&mut message, "me", current(None)));
    assert!(message["author"].get("avatarAsset").is_none());
    // Anyone else needs `enrich_people`; nothing is touched.
    let mut reply = json!({"author": author, "thread": {"participants": [author, {"id": "you", "avatarId": null}]}});
    let before = reply.clone();
    assert!(!enrich_known(&mut reply, "me", current(Some(&picture))));
    assert_eq!(reply, before);
}
