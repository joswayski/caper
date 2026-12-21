import { Link, createFileRoute } from "@tanstack/react-router";
import type { ReactNode } from "react";
import Wordmark from "../components/Wordmark";

// Mailbox that answers privacy and account-deletion requests.
const CONTACT = "privacy@caper.chat";
const COMPANY = "Valerio Group LLC";
const UPDATED = "December 20, 2026";
const LINK =
  "rounded-[var(--radius-small)] text-content underline underline-offset-4 transition-colors hover:text-terracotta-bright focus-visible:outline-2 focus-visible:outline-terracotta focus-visible:outline-offset-4";

const SUBPROCESSORS: ReadonlyArray<{ provider: string; role: string; details: string }> = [
  {
    provider: "Amazon Web Services (AWS)",
    role: "App hosting, Valkey, sign-in email",
    details:
      "Hosts the Caper API, WebSocket gateway, web app, and Valkey live-event cache, and sends sign-in and welcome emails (US East).",
  },
  {
    provider: "PlanetScale",
    role: "Primary database",
    details: "Hosts the PostgreSQL database storing accounts, spaces, channels, and messages.",
  },
  {
    provider: "Cloudflare",
    role: "Network, storage, voice, link previews",
    details:
      "Routes network traffic, stores attachments, avatars, space icons, and custom emoji in R2, carries real-time voice and screen-share media, and fetches link previews.",
  },
  {
    provider: "turbopuffer",
    role: "Search index",
    details:
      "Stores search indexes for messages, attachments, video frames, transcripts, GIFs, and custom emoji so you can search across your conversations (US East).",
  },
  {
    provider: "OpenRouter & AI model providers",
    role: "Transcription & search embeddings",
    details:
      "Transcribes voice messages, dictation, and video audio (Microsoft and ElevenLabs models by default), and generates search embeddings for messages and media (Google Gemini embedding models).",
  },
  {
    provider: "KLIPY",
    role: "GIFs & stickers",
    details:
      "Serves GIF and sticker search and media directly to your device when you open the picker or view a KLIPY GIF in chat.",
  },
  {
    provider: "Axiom",
    role: "Service logs",
    details: "Stores server error and connection-timing logs used to operate Caper.",
  },
  {
    provider: "Apple, Google, Mozilla, Microsoft",
    role: "Push notifications",
    details:
      "Deliver push alerts (APNs on iPhone and Mac, FCM on Android, and Web Push in browsers), including the sender and a short message preview.",
  },
  {
    provider: "GitHub",
    role: "App downloads & updates",
    details: "Hosts desktop installers, update manifests, and public release highlights.",
  },
];

export const Route = createFileRoute("/privacy")({
  head: () => ({
    meta: [
      { title: "Privacy — Caper" },
      { name: "description", content: "What Caper collects to run, who handles data for us, and your choices." },
      { property: "og:url", content: "https://caper.chat/privacy" },
      { property: "og:title", content: "Privacy — Caper" },
      { property: "og:description", content: "What Caper collects to run, who handles data for us, and your choices." },
    ],
  }),
  component: Privacy,
});

function Privacy() {
  return (
    <main className="grid min-h-dvh justify-items-center px-6 pt-[clamp(48px,10vh,96px)] pb-16 max-[480px]:px-5 max-[480px]:pt-8">
      <article className="w-full min-w-0 max-w-[640px] leading-[1.7] text-content-muted">
        <Wordmark />
        <h1 className="mt-12 mb-2 text-[clamp(2.2rem,7vw,3.1rem)] leading-[1.08] font-bold tracking-[-.025em] text-content max-[480px]:mt-9">
          Privacy
        </h1>
        <p className="mb-6 text-[.85rem] text-content-muted">Updated {UPDATED}</p>
        <p>
          Caper is operated by {COMPANY} and is a place to text and talk with your people. This page explains what we
          collect to run it, and what we don’t. It applies to caper.chat and the Caper apps for Mac, Windows, Linux,
          iPhone, and Android. See also our{" "}
          <Link className={LINK} to="/terms">
            Terms of Service
          </Link>
          .
        </p>

        <Section title="What we collect">
          <ul className="list-disc space-y-2 pl-5">
            <li>
              <b className="text-content">Your email address</b>, when you sign in. We use it only to send one-time
              sign-in codes and a welcome note.
            </li>
            <li>
              <b className="text-content">Your profile and preferences</b>: your username, display name, current profile
              picture and avatar history, custom typing status (emoji and word), DM privacy setting, blocked accounts,
              notification preferences, and sidebar space order.
            </li>
            <li>
              <b className="text-content">Messages and interactions</b>: channel messages, direct messages, group DMs,
              threads, replies, forwards, reactions, pins, synced unsent drafts (text and staged attachments), and
              scheduled messages.
            </li>
            <li>
              <b className="text-content">Files you attach</b>, stored so people in that conversation can open them.
              Media metadata (such as GPS location, camera details, and container tags) is stripped automatically:
              photos are re-encoded on your device before upload, and Caper also cleans photos, videos, audio, and RAW
              or tagged image files on the server before publishing them. Ordinary documents and archives stay
              untouched.
            </li>
            <li>
              <b className="text-content">Voice messages and dictation</b>: voice messages and their automatic
              transcripts are stored with the conversation. Recorded and live dictation audio is sent for transcription
              and not retained as audio or text by Caper after the words are returned to your composer; we keep a basic
              operational record of each transcription call (model, status, timing, cost, and text length).
            </li>
            <li>
              <b className="text-content">Your spaces and channels</b>: spaces you create or join, channels, roles,
              permissions, space icons, custom emoji, invite links (and who joined through them), and space audit logs
              (visible to members with audit-log access).
            </li>
            <li>
              <b className="text-content">Search and search history</b>: messages, voice notes, photos, GIFs, video
              frames and spoken video audio, shared PDFs, link previews, and custom emoji are indexed so you can search
              across your spaces and DMs. We also store your recent search queries per account so you can reuse them,
              and you can delete individual searches or clear your search history at any time.
            </li>
            <li>
              <b className="text-content">Feedback requests</b>: if you mention{" "}
              <code className="text-content">@feedback</code> or <code className="text-content">@caper</code> in a
              channel, thread, or DM, members of the Caper team gain access to read and reply in that conversation for
              context without joining it.
            </li>
            <li>
              <b className="text-content">A notification token or push subscription for your device</b>, if you allow
              notifications on iPhone, Mac, Android, or in a browser (Web Push). It lets us send you message alerts, and
              we stop using it when you log out on that device.
            </li>
            <li>
              <b className="text-content">Your time zone and country</b>: your device reports your IANA time zone (for
              example, <code className="text-content">America/New_York</code>) so people scheduling a DM to you can see
              your local time. Our network provider also reports your country from your connection, stored with your
              account so we can follow the rules that apply where you use Caper; your country isn’t shown to other
              users. Caper mascot squishes and flings count toward your account total and per-country totals on the
              public{" "}
              <Link className={LINK} to="/stats">
                stats page
              </Link>
              .
            </li>
            <li>
              <b className="text-content">Basic service logs</b>, such as errors and connection timings, used to keep
              Caper working. Sign-in requests record a one-way hash of your IP address to limit abuse.
            </li>
          </ul>
        </Section>

        <Section title="Voice calls and screen sharing">
          <p>
            Voice calls (in space channels and DMs) and screen shares (including computer sound) travel through
            Cloudflare’s real-time network to the other people in the call; they never pass through our AWS servers, and
            we don’t record calls or screen shares. We keep records of when you join and leave voice calls—used to count
            time spent in voice, including aggregate totals on our public{" "}
            <Link className={LINK} to="/stats">
              stats page
            </Link>
            , which never shows who was in a call—as well as when you share or watch a screen share (and whether audio
            was included) and call notices in DM history. The microphone test in audio settings runs on your device and
            isn’t uploaded.
          </p>
        </Section>

        <Section title="What we don’t do">
          <p>
            We don’t sell your data or run third-party tracking analytics. Caper sets a single cookie to keep you signed
            in. If you open the GIF and sticker picker, or view a KLIPY GIF or sticker sent in a message, your device
            connects directly to KLIPY (which sees your IP address and user agent, and may include sponsored results on
            mobile) under KLIPY’s own{" "}
            <a className={LINK} href="https://klipy.com/support/privacy-policy" rel="noreferrer" target="_blank">
              privacy policy
            </a>
            . Caper passes KLIPY an unlinkable, hashed ID so it can remember recent GIFs without learning who you are on
            Caper.
          </p>
        </Section>

        <Section title="Who handles data for us" id="subprocessors">
          <p className="mb-4">These third-party providers help run Caper:</p>
          <table className="w-full border-collapse text-left text-[.9rem] leading-[1.55]">
            <thead className="max-[600px]:hidden">
              <tr className="border-b border-border text-content">
                <th className="w-[30%] py-2.5 pr-4 font-bold">Provider</th>
                <th className="w-[26%] py-2.5 pr-4 font-bold">Role</th>
                <th className="py-2.5 font-bold">What it handles</th>
              </tr>
            </thead>
            <tbody className="divide-y divide-border">
              {SUBPROCESSORS.map((item) => (
                <tr key={item.provider} className="align-top max-[600px]:block max-[600px]:py-3">
                  <td className="py-3 pr-4 font-medium text-content max-[600px]:block max-[600px]:p-0">
                    {item.provider}
                  </td>
                  <td className="py-3 pr-4 text-content/85 max-[600px]:block max-[600px]:p-0 max-[600px]:text-[.82rem] max-[600px]:text-content-muted">
                    {item.role}
                  </td>
                  <td className="py-3 max-[600px]:mt-1 max-[600px]:block max-[600px]:p-0">{item.details}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </Section>

        <Section title="How long we keep it">
          <p>
            Messages and your account stay until they’re deleted. Deleted attachments are removed from storage about a
            day after deletion. Unsent uploads are removed within a day unless they’re staged in a synced draft, in
            which case they stay until you remove them from the draft or send it. Scheduled messages keep their status
            record after being sent, canceled, or failing. Leaving or being removed from a space or channel ends your
            access while keeping membership and audit records; removed custom emoji stay visible on older reactions that
            already used them. We keep a history of your sign-ins; one-time sign-in codes are removed after a week.
          </p>
        </Section>

        <Section title="Your choices">
          <p>
            You can change your username, display name, profile picture, typing status, and DM privacy setting at any
            time. To get a copy of your data, email{" "}
            <a className={LINK} href={`mailto:${CONTACT}`}>
              {CONTACT}
            </a>{" "}
            from the address you sign in with. To delete your account, see{" "}
            <a className={LINK} href="#delete-account">
              below
            </a>
            .
          </p>
        </Section>

        <Section title="Delete your account" id="delete-account">
          <p>
            Email{" "}
            <a className={LINK} href={`mailto:${CONTACT}?subject=Delete%20my%20Caper%20account`}>
              {CONTACT}
            </a>{" "}
            from the address you sign in with and ask us to delete your Caper account. Privacy settings in every Caper
            app link here. We’ll reply to confirm, then within 30 days:
          </p>
          <ul className="mt-3 list-disc space-y-2 pl-5">
            <li>remove your email address, username, and display name from your account;</li>
            <li>sign you out everywhere and stop sending you notifications;</li>
            <li>remove you from your spaces and channels.</li>
          </ul>
          <p className="mt-3">
            Like other chat apps, some things stay so the people you talked with keep their history. Messages and files
            you sent stay in their conversations, shown as from a deleted account and no longer linked to your email,
            username, or display name, for as long as those conversations exist. We keep a record of past sign-ins, with
            the one-way IP hash above, for security and to prevent abuse. If you own spaces, tell us whether to delete
            them or hand them to another member.
          </p>
        </Section>

        <Section title="Children">
          <p>Caper isn’t meant for children under 13, and we don’t knowingly collect their data.</p>
        </Section>

        <Section title="Changes">
          <p>If this policy changes, we’ll update this page and the date above.</p>
        </Section>
      </article>
    </main>
  );
}

function Section({ title, id, children }: Readonly<{ title: string; id?: string; children: ReactNode }>) {
  return (
    <section className="mt-10 scroll-mt-6" id={id}>
      <h2 className="mb-3 text-[1.15rem] font-bold tracking-[-.02em] text-content">{title}</h2>
      {children}
    </section>
  );
}
