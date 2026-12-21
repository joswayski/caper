import { Link, createFileRoute } from "@tanstack/react-router";
import type { ReactNode } from "react";
import Wordmark from "../components/Wordmark";

const CONTACT = "jose@caper.chat";
const COMPANY = "Valerio Group LLC";
const UPDATED = "December 20, 2026";
const REPOSITORY_URL = "https://github.com/joswayski/caper";
const LINK =
  "rounded-[var(--radius-small)] text-content underline underline-offset-4 transition-colors hover:text-terracotta-bright focus-visible:outline-2 focus-visible:outline-terracotta focus-visible:outline-offset-4";

export const Route = createFileRoute("/terms")({
  head: () => ({
    meta: [
      { title: "Terms of Service — Caper" },
      { name: "description", content: "Terms for using caper.chat and the official Caper apps." },
      { property: "og:url", content: "https://caper.chat/terms" },
      { property: "og:title", content: "Terms of Service — Caper" },
      { property: "og:description", content: "Terms for using caper.chat and the official Caper apps." },
    ],
  }),
  component: Terms,
});

function Terms() {
  return (
    <main className="grid min-h-dvh justify-items-center px-6 pt-[clamp(48px,10vh,96px)] pb-16 max-[480px]:px-5 max-[480px]:pt-8">
      <article className="w-full min-w-0 max-w-[640px] leading-[1.7] text-content-muted">
        <Wordmark />
        <h1 className="mt-12 mb-2 text-[clamp(2.2rem,7vw,3.1rem)] leading-[1.08] font-bold tracking-[-.025em] text-content max-[480px]:mt-9">
          Terms of Service
        </h1>
        <p className="mb-6 text-[.85rem] text-content-muted">Updated {UPDATED}</p>
        <p>
          These terms are between you and {COMPANY} and cover using the hosted Caper service at caper.chat and the
          official Caper apps for Mac, Windows, Linux, iPhone, and Android. By creating an account or using Caper, you
          agree to these terms and our{" "}
          <Link className={LINK} to="/privacy">
            Privacy Policy
          </Link>
          .
        </p>

        <Section title="Open source and the hosted service">
          <p>
            Caper’s source code is open source under the Apache License 2.0 on{" "}
            <a className={LINK} href={REPOSITORY_URL} rel="noreferrer" target="_blank">
              GitHub
            </a>
            . You’re free to read, modify, or self-host the code under that license. These terms apply to the hosted
            service we run at caper.chat and the official apps we distribute, not to your own self-hosted copies.
          </p>
        </Section>

        <Section title="Your account">
          <p>
            You must be at least 13 years old (or the minimum age to consent to online services where you live) to use
            Caper. Keep access to your sign-in email secure—you’re responsible for activity under your account. Don’t
            impersonate Caper staff or other people in a misleading way.
          </p>
        </Section>

        <Section title="Your content">
          <p>
            You keep ownership of everything you post, upload, or share on Caper. To run the service, you give us a
            limited, non-exclusive license to store, copy, clean media metadata from, transcribe (for voice messages and
            dictation), generate previews for, and deliver your content to the people in your conversations. You’re
            responsible for making sure you have the right to share whatever you post or upload.
          </p>
        </Section>

        <Section title="Acceptable use">
          <p className="mb-3">Don’t use Caper to:</p>
          <ul className="list-disc space-y-2 pl-5">
            <li>
              break the law or share illegal content, including child sexual abuse material (CSAM) or exploitation;
            </li>
            <li>harass, threaten, stalk, dox, or impersonate others;</li>
            <li>distribute malware, phishing links, scams, or harmful files;</li>
            <li>send spam, scrape user data, or bypass rate limits, blocks, or channel permissions;</li>
            <li>interfere with, overload, or attempt to break Caper’s servers, network, or other people’s access.</li>
          </ul>
        </Section>

        <Section title="Moderation and enforcement">
          <p>
            Space owners and moderators manage their own spaces using roles, channel permissions, member removals, and
            audit logs. You can block accounts and control who can direct-message you in Privacy settings. To protect
            people and keep Caper safe and usable, we may remove content, revoke invite links, or suspend or terminate
            accounts that violate these terms or harm the service. To report abuse or send a copyright (DMCA) notice,
            email{" "}
            <a className={LINK} href={`mailto:${CONTACT}`}>
              {CONTACT}
            </a>
            .
          </p>
        </Section>

        <Section title="Limits and pricing">
          <p>
            Caper is currently free and subject to the published{" "}
            <Link className={LINK} to="/docs/limits">
              product limits
            </Link>
            , which may change as the service evolves. If we introduce optional paid features in the future, we’ll share
            clear pricing and terms before you pay anything and won’t silently charge existing accounts.
          </p>
        </Section>

        <Section title="Third-party services">
          <p>
            Some features connect to external services—such as KLIPY for GIFs and stickers or external sites for link
            previews—which are governed by their own terms and privacy policies.
          </p>
        </Section>

        <Section title="Availability and disclaimers">
          <p>
            Caper is provided “as is” and “as available.” We work hard to keep it fast and reliable, but we can’t
            guarantee uninterrupted uptime or that the service will always be error-free. To the fullest extent
            permitted by law, we aren’t liable for indirect, incidental, special, or consequential damages, or for loss
            of data or profits arising from your use of Caper.
          </p>
        </Section>

        <Section title="Ending your use and changes">
          <p>
            You can stop using Caper or request account deletion at any time on our{" "}
            <Link className={LINK} to="/privacy" hash="delete-account">
              Privacy page
            </Link>
            . If we update these terms, we’ll update this page and the date above. Continuing to use Caper after changes
            take effect means you accept the updated terms.
          </p>
        </Section>

        <Section title="Contact">
          <p>
            Questions about these terms, abuse reports, or copyright notices: contact {COMPANY} at{" "}
            <a className={LINK} href={`mailto:${CONTACT}`}>
              {CONTACT}
            </a>
            .
          </p>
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
