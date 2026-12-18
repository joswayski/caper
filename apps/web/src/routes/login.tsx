import { Link, createFileRoute, useNavigate } from "@tanstack/react-router";
import { FormEvent, useEffect, useRef, useState } from "react";
import { AccountApiError, getAccount, requestEmailCode, verifyEmailCode } from "../account/client";
import { fieldClass, primaryButtonClass, Spinner } from "../account/controls";
import Wordmark from "../components/Wordmark";
import InviteContext from "../spaces/InviteContext";
import { signedInPath } from "../spaces/client";

export const Route = createFileRoute("/login")({
  head: () => ({ meta: [{ title: "Sign in — Caper" }] }),
  component: Login,
});

/** The API sends at most 3 codes per email every 15 minutes; with none left it says how long to wait. */
const RESEND_COOLDOWN_MS = 60_000;
const MAX_RESENDS = 2;

/** A live m:ss countdown under an hour; "4h 12m" past that. */
function countdown(milliseconds: number) {
  const seconds = Math.max(0, Math.ceil(milliseconds / 1000));
  if (seconds < 3600) return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
  // Rounds up to the minute so the wait shown is never shorter than the real one.
  const totalMinutes = Math.ceil(seconds / 60);
  const hours = Math.floor(totalMinutes / 60);
  const minutes = totalMinutes % 60;
  return minutes ? `${hours}h ${minutes}m` : `${hours}h`;
}

function loginError(error: unknown, step: "email" | "code", lockedOut = false) {
  if (error instanceof AccountApiError) {
    if (error.status === 401 && error.attemptsRemaining === 0)
      return lockedOut
        ? "Too many incorrect attempts. Try again once the cooldown ends."
        : "Too many incorrect attempts. Request a new code to continue.";
    if (error.status === 401) return "That code is invalid or expired. Double-check it or request a new one.";
    if (error.status === 400)
      return step === "code" ? "Enter a valid 6-character code." : "Enter a valid email address.";
    if (error.status === 429)
      return typeof error.retryAfterSeconds === "number"
        ? `Too many codes requested. Try again in ${countdown(error.retryAfterSeconds * 1000)}.`
        : "Too many codes requested. Try again later.";
    if (error.status === 503) return "Sign-in is temporarily unavailable. Try again in a moment.";
  }
  if (error instanceof TypeError) return "Couldn’t reach Caper. Check your connection and try again.";
  return "Something went wrong. Please try again.";
}

function LoginError({ message, stale }: { message: string; stale: boolean }) {
  return (
    <p
      className={`mt-5 rounded-control border border-danger bg-danger-wash px-3.5 py-3 leading-[1.5] transition-opacity duration-150 ${stale ? "opacity-55" : ""}`}
      role="alert"
    >
      {message}
    </p>
  );
}

function Login() {
  const navigate = useNavigate();
  const [email, setEmail] = useState("");
  const [challengeId, setChallengeId] = useState<string>();
  const [code, setCode] = useState("");
  const [attemptsRemaining, setAttemptsRemaining] = useState<number>();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<string>();
  // An outdated error stays in place, dimmed, until the next result replaces it, so the form never jumps.
  const [errorStale, setErrorStale] = useState(false);
  const [resendsRemaining, setResendsRemaining] = useState(MAX_RESENDS);
  const [resendAt, setResendAt] = useState(0);
  const [now, setNow] = useState(() => Date.now());
  const [notice, setNotice] = useState<string>();
  const emailInput = useRef<HTMLInputElement>(null);
  const codeInput = useRef<HTMLInputElement>(null);
  const lastSubmittedCode = useRef<string>(undefined);

  // Requests keep the field focused (read-only, not disabled) so a retry needs no extra click.
  useEffect(() => {
    if (!pending) (challengeId ? codeInput : emailInput).current?.focus();
  }, [pending, challengeId]);

  // Tick only while the resend countdown is visible and active.
  useEffect(() => {
    if (!challengeId || resendAt <= Date.now()) return;
    let timer: number | undefined;
    const stop = () => {
      if (timer !== undefined) {
        window.clearInterval(timer);
        timer = undefined;
      }
    };
    const tick = () => {
      const current = Date.now();
      setNow(current);
      if (current >= resendAt) stop();
    };
    const sync = () => {
      if (document.hidden || Date.now() >= resendAt) {
        stop();
        if (Date.now() >= resendAt) setNow(Date.now());
      } else if (timer === undefined) {
        tick();
        if (Date.now() < resendAt) timer = window.setInterval(tick, 1000);
      }
    };
    sync();
    document.addEventListener("visibilitychange", sync);
    return () => {
      stop();
      document.removeEventListener("visibilitychange", sync);
    };
  }, [challengeId, resendAt]);

  useEffect(() => {
    void getAccount()
      .then((account) => {
        if (account) void navigate({ href: signedInPath(account, window.location.search), replace: true });
      })
      .catch(() => undefined);
  }, [navigate]);

  function showError(message: string | undefined) {
    setError(message);
    setErrorStale(false);
  }

  async function sendCode(resend = false) {
    if (pending) return;
    setPending(true);
    try {
      const result = await requestEmailCode(email);
      const cooldownMs =
        typeof result.resendAfterSeconds === "number"
          ? Math.max(0, result.resendAfterSeconds) * 1000
          : RESEND_COOLDOWN_MS;
      const nextRemaining =
        typeof result.resendsRemaining === "number"
          ? Math.max(0, result.resendsRemaining)
          : resend
            ? Math.max(0, resendsRemaining - 1)
            : MAX_RESENDS;
      const timestamp = Date.now();
      setChallengeId(result.challengeId);
      setCode("");
      lastSubmittedCode.current = undefined;
      setAttemptsRemaining(undefined);
      setResendAt(cooldownMs > 0 ? timestamp + cooldownMs : 0);
      setNow(timestamp);
      setResendsRemaining(nextRemaining);
      showError(undefined);
      setNotice(
        result.reused
          ? nextRemaining > 0 && cooldownMs > 0
            ? "We already sent a code to this email. Enter it below, or wait a moment to request a new one."
            : "We already sent a code to this email. Enter it below."
          : resend
            ? "New code sent. Previous codes are no longer valid."
            : undefined,
      );
    } catch (requestError) {
      showError(loginError(requestError, "email"));
    } finally {
      setPending(false);
    }
  }

  function requestCode(event: FormEvent) {
    event.preventDefault();
    void sendCode();
  }

  async function submitCode(value: string) {
    if (!challengeId || pending || attemptsRemaining === 0 || value.length !== 6) return;
    lastSubmittedCode.current = value;
    setPending(true);
    try {
      const account = await verifyEmailCode(challengeId, value);
      await navigate({ href: signedInPath(account, window.location.search, { autoJoin: true }) });
    } catch (verifyError) {
      const exhausted = verifyError instanceof AccountApiError && verifyError.attemptsRemaining === 0;
      if (verifyError instanceof AccountApiError) {
        setAttemptsRemaining(verifyError.attemptsRemaining);
        if (exhausted) setCode("");
      }
      const lockedOut = exhausted && resendsRemaining <= 0 && resendAt > Date.now();
      showError(loginError(verifyError, "code", lockedOut));
    } finally {
      setPending(false);
    }
  }

  function verifyCode(event: FormEvent) {
    event.preventDefault();
    void submitCode(code);
  }

  return (
    <main className="grid min-h-dvh place-items-start justify-items-center px-6 pt-[clamp(48px,10vh,96px)] pb-12 max-[480px]:px-5 max-[480px]:pt-8">
      <section className="w-full max-w-[440px]">
        <Wordmark />
        <InviteContext action="Sign in to join" />
        <h1 className="mt-14 mb-1 text-[clamp(2.2rem,7vw,3.1rem)] leading-[1.08] font-bold tracking-[-.025em] max-[480px]:mt-[42px]">
          {challengeId ? "Check your email" : "Welcome to Caper"}
        </h1>
        {challengeId ? (
          <>
            <p className="leading-[1.65] text-content-muted">
              We sent a 6-character code to <strong className="wrap-anywhere text-content">{email.trim()}</strong>. It
              expires in 10 minutes.
            </p>
            <form onSubmit={(event) => void verifyCode(event)}>
              <label className="my-2 mt-5 block text-[.9rem] font-bold" htmlFor="code">
                Sign-in code
              </label>
              <input
                ref={codeInput}
                className={fieldClass}
                id="code"
                name="code"
                value={code}
                onChange={(event) => {
                  // No maxLength: it would truncate a pasted " ABC-123" before it is cleaned up.
                  const cleaned = event.target.value
                    .toUpperCase()
                    .replace(/[^A-HJKMNPQRSTWXYZ2-9]/g, "")
                    .slice(0, 6);
                  setCode(cleaned);
                  if (attemptsRemaining !== 0) setErrorStale(true);
                  if (cleaned.length === 6 && cleaned !== lastSubmittedCode.current) void submitCode(cleaned);
                }}
                autoComplete="one-time-code"
                autoCapitalize="characters"
                spellCheck={false}
                placeholder="e.g. ABC234"
                pattern="[A-HJKMNPQRSTWXYZ2-9]{6}"
                readOnly={pending}
                disabled={attemptsRemaining === 0}
                required
                autoFocus
              />
              {error && <LoginError message={error} stale={errorStale || pending} />}
              {attemptsRemaining === 1 && (
                <p className="mt-3 text-[.9rem] leading-[1.5] font-bold" role="status">
                  One try left — double-check your code before continuing.
                </p>
              )}
              {notice && !error && (
                <p className="mt-3 text-[.9rem] leading-[1.5] text-content-muted" role="status">
                  {notice}
                </p>
              )}
              {attemptsRemaining === 0 && resendsRemaining <= 0 && resendAt > now ? null : attemptsRemaining === 0 ? (
                <button
                  className={`${primaryButtonClass} mt-3 min-w-[14.5rem] tabular-nums`}
                  type="button"
                  disabled={pending || resendAt > now}
                  aria-busy={pending}
                  onClick={() => void sendCode(true)}
                >
                  {pending ? (
                    <>
                      <Spinner />
                      Sending…
                    </>
                  ) : resendAt > now ? (
                    <>New code in {countdown(resendAt - now)}</>
                  ) : (
                    <>
                      Email me a new code <span aria-hidden="true">→</span>
                    </>
                  )}
                </button>
              ) : (
                <button
                  className={`${primaryButtonClass} mt-3 min-w-[12.5rem]`}
                  type="submit"
                  disabled={pending || code.length !== 6}
                  aria-busy={pending}
                >
                  {pending ? (
                    <>
                      <Spinner />
                      Checking…
                    </>
                  ) : (
                    <>
                      Continue <span aria-hidden="true">→</span>
                    </>
                  )}
                </button>
              )}
              <button
                className="cursor-pointer border-0 bg-transparent py-4 text-[.85rem] text-content-muted transition-colors duration-150 enabled:hover:text-content focus-visible:outline-2 focus-visible:outline-terracotta focus-visible:outline-offset-4"
                type="button"
                disabled={pending}
                onClick={() => {
                  setChallengeId(undefined);
                  setCode("");
                  showError(undefined);
                  setAttemptsRemaining(undefined);
                  setNotice(undefined);
                  setResendsRemaining(MAX_RESENDS);
                  setResendAt(0);
                }}
              >
                Use a different email
              </button>
              {resendsRemaining <= 0 && resendAt > now ? (
                <p className="text-[.85rem] leading-[1.5] text-content-muted tabular-nums">
                  {attemptsRemaining === 0
                    ? `You can request a new code in ${countdown(resendAt - now)}.`
                    : `Still didn’t get it? Check your spam folder. You can request a new code in ${countdown(resendAt - now)}.`}
                </p>
              ) : (
                attemptsRemaining !== 0 && (
                  <button
                    className="ml-5 cursor-pointer border-0 bg-transparent py-4 text-[.85rem] text-content-muted tabular-nums transition-colors duration-150 enabled:hover:text-content disabled:cursor-default disabled:opacity-60 focus-visible:outline-2 focus-visible:outline-terracotta focus-visible:outline-offset-4"
                    type="button"
                    disabled={pending || resendAt > now}
                    onClick={() => void sendCode(true)}
                  >
                    {resendAt > now ? `Resend code in ${countdown(resendAt - now)}` : "Resend code"}
                  </button>
                )
              )}
            </form>
          </>
        ) : (
          <>
            <p className="leading-[1.65] text-content-muted">Enter your email to sign in or create an account.</p>
            <form onSubmit={(event) => void requestCode(event)}>
              <label className="my-2 mt-5 block text-[.9rem] font-bold" htmlFor="email">
                Email address
              </label>
              <input
                ref={emailInput}
                className={fieldClass}
                id="email"
                name="email"
                type="email"
                value={email}
                onChange={(event) => {
                  setEmail(event.target.value);
                  setErrorStale(true);
                }}
                autoComplete="email"
                placeholder="you@example.com"
                readOnly={pending}
                required
                autoFocus
              />
              {error && <LoginError message={error} stale={errorStale || pending} />}
              <button
                className={`${primaryButtonClass} mt-3 min-w-[12.5rem]`}
                type="submit"
                disabled={pending}
                aria-busy={pending}
              >
                {pending ? (
                  <>
                    <Spinner />
                    Sending…
                  </>
                ) : (
                  <>
                    Email me a code <span aria-hidden="true">→</span>
                  </>
                )}
              </button>
              <p className="mt-5 text-[.8rem] leading-[1.5] text-content-muted">
                By continuing, you agree to our{" "}
                <Link
                  className="rounded-[var(--radius-small)] text-content underline underline-offset-4 transition-colors hover:text-terracotta-bright focus-visible:outline-2 focus-visible:outline-terracotta focus-visible:outline-offset-4"
                  to="/terms"
                >
                  Terms
                </Link>{" "}
                and{" "}
                <Link
                  className="rounded-[var(--radius-small)] text-content underline underline-offset-4 transition-colors hover:text-terracotta-bright focus-visible:outline-2 focus-visible:outline-terracotta focus-visible:outline-offset-4"
                  to="/privacy"
                >
                  Privacy Policy
                </Link>
                .
              </p>
            </form>
          </>
        )}
      </section>
    </main>
  );
}
