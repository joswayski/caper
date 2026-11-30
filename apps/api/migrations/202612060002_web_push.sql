-- Web Push (RFC 8030/8291) as a fourth push transport. A browser subscription's
-- endpoint is the address; its ECDH public key and auth secret (base64url) are
-- needed to encrypt every message. Additive: older API pods never select these.
ALTER TABLE notification_devices
    DROP CONSTRAINT notification_devices_transport_check,
    ADD CONSTRAINT notification_devices_transport_check
        CHECK (transport IN ('apns', 'apnsSandbox', 'fcm', 'webPush')),
    ADD COLUMN web_push_p256dh text,
    ADD COLUMN web_push_auth text;
