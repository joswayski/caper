package chat.caper.android.voice

import chat.caper.android.model.JoinResponse
import chat.caper.android.model.MediaSnapshot
import chat.caper.android.model.SpectatorSnapshot
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ScreenShareTest {
    private val json = Json { ignoreUnknownKeys = true }

    @Test fun capturesTheWholeScreenWithinTheCallsCap() {
        // A 1080×2400 phone is over 1080p's long side upright and turned: both scale by 0.8, in proportion.
        assertEquals(864 to 1920, screenShareSize(1080, 2400, 1080))
        assertEquals(1920 to 864, screenShareSize(2400, 1080, 1080))
        // A tablet's short side is the limit; smaller screens keep their own size.
        assertEquals(1080 to 1728, screenShareSize(1600, 2560, 1080))
        assertEquals(720 to 1280, screenShareSize(720, 1280, 1080))
        // Encoders take even sizes.
        assertEquals(712 to 1270, screenShareSize(713, 1271, 1080))
    }

    @Test fun joinCarriesTheShareSettingsAndOlderApisDoNot() {
        val joined = json.decodeFromString<JoinResponse>(
            """{"token":"t","id":"me","iceServers":[],"screenShare":{"maxShares":2,"maxHeight":1080,"maxFrameRate":60,"maxBitrateKbps":8000,"checkAfterSeconds":1800,"answerWithinSeconds":60}}""",
        )
        assertEquals(2, joined.screenShare?.maxShares)
        assertEquals(8000, joined.screenShare?.maxBitrateKbps)
        assertEquals(1800L, joined.screenShare?.checkAfterSeconds)
        assertNull(json.decodeFromString<JoinResponse>("""{"token":"t","id":"me","iceServers":[]}""").screenShare)
    }

    @Test fun sharersComeFromScreenTracksPresenceAndYourOwnLiveShare() {
        val call = json.decodeFromString<MediaSnapshot>(
            """{"participants":[
                {"id":"me","name":"Me","muted":false,"deafened":false,"tracks":[{"id":"m0","kind":"microphone"},{"id":"s0","kind":"screen"}]},
                {"id":"ana","name":"Ana","muted":false,"deafened":false,"tracks":[{"id":"m1","kind":"microphone"},{"id":"s1","kind":"screen"},{"id":"a1","kind":"screenAudio"}]},
                {"id":"bo","name":"Bo","muted":false,"deafened":false,"tracks":[{"id":"m2","kind":"microphone"}]}
            ]}""",
        )
        val starting = VoiceState(participants = call.participants, selfId = "me", screenShare = OwnScreenShare(published = false))
        // Your share counts once the server accepted it, whatever an older roster says.
        assertEquals(listOf("ana"), starting.sharers().map { it.id })
        assertEquals(listOf("me", "ana"), starting.copy(screenShare = OwnScreenShare(published = true)).sharers().map { it.id })
        // People outside the call see presence, which has no tracks.
        val presence = json.decodeFromString<SpectatorSnapshot>(
            """{"revision":3,"participants":[{"id":"ana","name":"Ana","muted":false,"deafened":false,"sharing":true},{"id":"bo","name":"Bo","muted":false,"deafened":false,"own":true}]}""",
        )
        assertEquals(listOf(true, false), presence.participants.map { it.asParticipant().sharingScreen })
        // Your account's seats (on any device) are marked; absent means someone else's.
        assertEquals(listOf(false, true), presence.participants.map { it.asParticipant().own })
    }
}
