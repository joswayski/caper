use super::*;

async fn post(s: &AppState, route: &str, token: &str, body: Value) -> (StatusCode, Value) {
    call(
        app(s.clone()),
        "POST",
        &format!("/api/media/{route}"),
        Some(token),
        body,
    )
    .await
}

fn share(mid: &str, audio_mid: Option<&str>) -> Value {
    let mut body = json!({"mid":mid,"sessionDescription":{"type":"offer","sdp":"v=0"}});
    if let Some(audio) = audio_mid {
        body["audioMid"] = json!(audio);
    }
    body
}

fn microphone(mid: &str) -> Value {
    json!({"kind":"microphone","mid":mid,"sessionDescription":{"type":"offer","sdp":"v=0"}})
}

async fn participant<T>(s: &AppState, id: &Value, read: impl Fn(&Participant) -> T) -> T {
    let id: Uuid = id.as_str().unwrap().parse().unwrap();
    read(&s.registry.lock().await.participants[&id])
}

fn kinds(p: &Participant) -> Vec<(String, Kind)> {
    let mut kinds: Vec<_> = p.tracks.iter().map(|(m, t)| (m.clone(), t.kind)).collect();
    kinds.sort_by(|a, b| a.0.cmp(&b.0));
    kinds
}

/// MIDs closed at the provider, or still queued to close.
async fn closing(s: &AppState, mock: &Mock) -> Vec<(String, String)> {
    let mut mids = mock.closes.lock().await.clone();
    mids.extend(
        s.registry
            .lock()
            .await
            .cleanup
            .iter()
            .filter_map(|job| match &job.action {
                CleanupAction::Close { session, mid } => Some((session.clone(), mid.clone())),
                _ => None,
            }),
    );
    mids
}

#[tokio::test]
async fn screen_shares_publish_limit_and_stop_without_the_microphone() {
    let (s, mock) = state();
    let a = joined(&s, "a").await;
    let b = joined(&s, "b").await;
    let c = joined(&s, "c").await;
    let (ta, tb, tc) = (
        a["token"].as_str().unwrap(),
        b["token"].as_str().unwrap(),
        c["token"].as_str().unwrap(),
    );
    assert_eq!(a["screenShare"]["maxShares"], 2);
    assert_eq!(a["screenShare"]["maxHeight"], 1080);
    assert_eq!(a["screenShare"]["maxFrameRate"], 60);
    assert_eq!(a["screenShare"]["checkAfterSeconds"], 30 * 60);
    assert_eq!(a["screenShare"]["answerWithinSeconds"], 60);
    assert_eq!(
        post(&s, "publish", ta, microphone("0")).await.0,
        StatusCode::OK
    );

    // Video and computer sound publish together, with one SDP exchange.
    let (status, shared) = post(&s, "share", ta, share("1", Some("2"))).await;
    assert_eq!(status, StatusCode::OK, "{shared}");
    assert_eq!(shared["sessionDescription"]["type"], "answer");
    let video = shared["trackId"].as_str().unwrap().to_owned();
    assert!(shared["audioTrackId"].is_string());
    assert_eq!(
        participant(&s, &a["id"], kinds).await,
        [
            ("0".into(), Kind::Microphone),
            ("1".into(), Kind::Screen),
            ("2".into(), Kind::ScreenAudio)
        ]
    );
    let (_, presence) = call(
        app(s.clone()),
        "GET",
        "/api/media/presence",
        None,
        json!({}),
    )
    .await;
    let sharing: Vec<_> = presence["participants"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["sharing"] == true)
        .map(|p| p["id"].clone())
        .collect();
    assert_eq!(sharing, [a["id"].clone()]);

    let (status, again) = post(&s, "share", ta, share("3", None)).await;
    assert_eq!(
        (status, &again["code"]),
        (StatusCode::CONFLICT, &json!("already_sharing"))
    );
    // Two shares per call by default; the third person waits.
    assert_eq!(
        post(&s, "share", tb, share("1", None)).await.0,
        StatusCode::OK
    );
    let (status, full) = post(&s, "share", tc, share("1", None)).await;
    assert_eq!(
        (status, &full["code"]),
        (StatusCode::CONFLICT, &json!("share_limit"))
    );

    // Watching is a subscription to the share's video.
    let (status, watched) = post(&s, "subscribe", tb, json!({"trackId":video})).await;
    assert_eq!(status, StatusCode::OK, "{watched}");
    assert_eq!(
        participant(&s, &b["id"], |p| p.subscriptions.len()).await,
        1
    );

    // Stopping closes the video, the sound and everyone watching, never the
    // microphone, and frees a share for someone else.
    assert_eq!(
        post(&s, "share-stop", ta, json!({})).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        participant(&s, &a["id"], kinds).await,
        [("0".into(), Kind::Microphone)]
    );
    assert_eq!(
        participant(&s, &b["id"], |p| p.subscriptions.len()).await,
        0
    );
    let a_session = participant(&s, &a["id"], |p| p.session.clone()).await;
    let b_pulls = participant(&s, &b["id"], |p| p.pull_session().clone()).await;
    let closed = closing(&s, &mock).await;
    for expected in [
        (a_session.clone(), "1".to_owned()),
        (a_session.clone(), "2".into()),
        (b_pulls, "remote-mid".into()),
    ] {
        assert!(closed.contains(&expected), "{expected:?} not in {closed:?}");
    }
    assert!(!closed.contains(&(a_session, "0".into())));
    assert_eq!(
        post(&s, "share", tc, share("1", None)).await.0,
        StatusCode::OK
    );
    // A retry after a lost response still succeeds.
    assert_eq!(
        post(&s, "share-stop", ta, json!({})).await.0,
        StatusCode::NO_CONTENT
    );
    // A share's own MIDs can't be republished as a microphone, and the
    // microphone slot stays single.
    assert_eq!(
        post(&s, "publish", tc, microphone("5")).await.0,
        StatusCode::OK
    );
    assert_eq!(
        post(&s, "publish", tc, microphone("6")).await.0,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn joins_pull_microphones_and_restarts_keep_screen_video() {
    let (s, _) = state();
    let a = joined(&s, "a").await;
    let ta = a["token"].as_str().unwrap();
    assert_eq!(
        post(&s, "publish", ta, microphone("0")).await.0,
        StatusCode::OK
    );
    assert_eq!(
        post(&s, "share", ta, share("1", Some("2"))).await.0,
        StatusCode::OK
    );
    let microphone = participant(&s, &a["id"], |p| p.tracks["0"].id).await;
    // Screens play only for people who open them, so a join never pulls one.
    let sources: Vec<_> = public_sources_locked(&*s.registry.lock().await)
        .into_iter()
        .map(|pull| pull.track_id)
        .collect();
    assert_eq!(sources, [microphone]);
    let restart = "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:0\r\na=sendonly\r\n\
                   m=video 9 UDP/TLS/RTP/SAVPF 96\r\na=mid:1\r\na=sendonly\r\n\
                   m=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:2\r\na=sendonly\r\n";
    assert!(participant(&s, &a["id"], |p| sdp_restart_valid(restart, p)).await);
    // Sending video on a MID that holds no screen share stays refused.
    let stray = "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=mid:7\r\na=sendonly\r\n";
    assert!(!participant(&s, &a["id"], |p| sdp_restart_valid(stray, p)).await);
}

#[tokio::test]
async fn an_unanswered_still_sharing_check_stops_only_the_share() {
    let (s, _) = state();
    let a = joined(&s, "a").await;
    let ta = a["token"].as_str().unwrap();
    assert_eq!(
        post(&s, "publish", ta, microphone("0")).await.0,
        StatusCode::OK
    );
    assert_eq!(
        post(&s, "share", ta, share("1", None)).await.0,
        StatusCode::OK
    );
    let set_confirmed = |ago: Duration| {
        let s = s.clone();
        let id: Uuid = a["id"].as_str().unwrap().parse().unwrap();
        async move {
            let mut r = s.registry.lock().await;
            r.participants
                .get_mut(&id)
                .unwrap()
                .share
                .as_mut()
                .unwrap()
                .confirmed = Timestamp::now() - ago;
        }
    };
    // Asked but still within the answer window: the share keeps running,
    // and answering starts a fresh period.
    set_confirmed(SHARE_CHECK + SHARE_ANSWER - Duration::from_secs(5)).await;
    expire_sessions(&s).await.unwrap();
    assert!(participant(&s, &a["id"], |p| p.share.is_some()).await);
    assert_eq!(
        post(&s, "share-confirm", ta, json!({})).await.0,
        StatusCode::NO_CONTENT
    );
    assert!(
        participant(&s, &a["id"], |p| p.share.unwrap().confirmed.elapsed()).await
            < Duration::from_secs(5)
    );
    // Nobody answered: the share ends and the sharer stays in the call.
    set_confirmed(SHARE_CHECK + SHARE_ANSWER).await;
    expire_sessions(&s).await.unwrap();
    assert!(participant(&s, &a["id"], |p| p.share.is_none()).await);
    assert_eq!(
        participant(&s, &a["id"], kinds).await,
        [("0".into(), Kind::Microphone)]
    );
    let (status, body) = post(&s, "share-confirm", ta, json!({})).await;
    assert_eq!(
        (status, &body["code"]),
        (StatusCode::NOT_FOUND, &json!("not_sharing"))
    );
}

#[tokio::test]
async fn mac_share_sound_publishes_from_its_own_session() {
    let (s, mock) = state();
    let a = joined(&s, "a").await;
    let b = joined(&s, "b").await;
    let (ta, tb) = (a["token"].as_str().unwrap(), b["token"].as_str().unwrap());
    let sound = |mid: &str| json!({"mid":mid,"sessionDescription":{"type":"offer","sdp":"v=0"}});
    assert_eq!(
        post(&s, "publish", ta, microphone("0")).await.0,
        StatusCode::OK
    );
    // Sound belongs to a running share.
    let (status, body) = post(&s, "share-audio", ta, sound("0")).await;
    assert_eq!(
        (status, &body["code"]),
        (StatusCode::NOT_FOUND, &json!("not_sharing"))
    );
    assert_eq!(
        post(&s, "share", ta, share("1", None)).await.0,
        StatusCode::OK
    );
    // The sound connection's MID 0 is not the microphone's MID 0.
    let (status, added) = post(&s, "share-audio", ta, sound("0")).await;
    assert_eq!(status, StatusCode::OK, "{added}");
    assert_eq!(added["sessionDescription"]["type"], "answer");
    let sound_track: Uuid = added["audioTrackId"].as_str().unwrap().parse().unwrap();
    assert_eq!(
        participant(&s, &a["id"], kinds).await,
        [
            ("0".into(), Kind::Microphone),
            ("1".into(), Kind::Screen),
            ("sound:0".into(), Kind::ScreenAudio)
        ]
    );
    let a_session = participant(&s, &a["id"], |p| p.session.clone()).await;
    let sound_session = participant(&s, &a["id"], |p| {
        p.tracks["sound:0"].sender.as_ref().unwrap().session.clone()
    })
    .await;
    assert_ne!(sound_session, a_session);
    assert!(participant(&s, &a["id"], |p| p.share.unwrap().audio).await);
    // One sound per share.
    assert_eq!(
        post(&s, "share-audio", ta, sound("0")).await.0,
        StatusCode::CONFLICT
    );

    // Fresh TURN credentials restart ICE on the sound's own session, and only
    // with the call's current TURN generation and a single sendonly audio MID.
    let restart_sdp = |generation: &Value, sdp: &str| json!({"generation":generation,"sessionDescription":{"type":"offer","sdp":sdp}});
    let valid_sound_sdp = "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:0\r\na=sendonly\r\n";
    let restart = |generation: &Value| restart_sdp(generation, valid_sound_sdp);
    let stale = json!(Uuid::new_v4());
    assert_eq!(
        post(&s, "share-audio-restart", ta, restart(&stale)).await.0,
        StatusCode::CONFLICT
    );
    // Reject unvalidated/malformed/extra-track SDPs before contacting provider.
    for bad_sdp in [
        "v=0",
        "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:9\r\na=sendonly\r\n",
        "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:0\r\na=sendrecv\r\n",
        "v=0\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=mid:0\r\na=sendonly\r\n",
        "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:0\r\na=sendonly\r\nm=video 9 UDP/TLS/RTP/SAVPF 96\r\na=mid:1\r\na=sendonly\r\n",
    ] {
        assert_eq!(
            post(
                &s,
                "share-audio-restart",
                ta,
                restart_sdp(&a["turn"]["generation"], bad_sdp),
            )
            .await
            .0,
            StatusCode::BAD_REQUEST,
            "should reject bad share-audio-restart SDP: {bad_sdp:?}"
        );
    }
    // Main-session restart_ice must not treat the separate-session `sound:0`
    // entry as a valid main-session sendonly MID.
    assert_eq!(
        post(
            &s,
            "restart-ice",
            ta,
            json!({
                "generation": a["turn"]["generation"],
                "sequence": 1,
                "sessionDescription": {
                    "type": "offer",
                    "sdp": "v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=mid:sound:0\r\na=sendonly\r\n"
                }
            }),
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let (status, restarted) = post(
        &s,
        "share-audio-restart",
        ta,
        restart(&a["turn"]["generation"]),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{restarted}");
    assert_eq!(restarted["sessionDescription"]["type"], "answer");
    assert_eq!(
        *mock.restarted.lock().unwrap(),
        std::slice::from_ref(&sound_session)
    );
    // Someone without share sound has nothing to restart.
    let (status, body) = post(
        &s,
        "share-audio-restart",
        tb,
        restart(&b["turn"]["generation"]),
    )
    .await;
    assert_eq!(
        (status, &body["code"]),
        (StatusCode::NOT_FOUND, &json!("not_sharing"))
    );

    // Watchers pull the sound from the session that sends it.
    let (status, pulled) = post(&s, "subscribe", tb, json!({"trackId":sound_track})).await;
    assert_eq!(status, StatusCode::OK, "{pulled}");
    assert_eq!(
        mock.pulled_from.lock().unwrap().last(),
        Some(&sound_session)
    );

    // Stopping closes the sound on its own session and leaves the microphone.
    assert_eq!(
        post(&s, "share-stop", ta, json!({})).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        participant(&s, &a["id"], kinds).await,
        [("0".into(), Kind::Microphone)]
    );
    let closed = closing(&s, &mock).await;
    for expected in [
        (sound_session, "0".to_owned()),
        (a_session.clone(), "1".into()),
    ] {
        assert!(closed.contains(&expected), "{expected:?} not in {closed:?}");
    }
    assert!(!closed.contains(&(a_session, "0".into())));

    // A share that already carries sound from `audioMid` can't add more.
    assert_eq!(
        post(&s, "share", ta, share("2", Some("3"))).await.0,
        StatusCode::OK
    );
    assert_eq!(
        post(&s, "share-audio", ta, sound("0")).await.0,
        StatusCode::CONFLICT
    );
}
