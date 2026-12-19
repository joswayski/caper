import { withPicture, type PersonPicture } from "./pictures.ts";
import { withProfile, type Profiles } from "./profiles.ts";
import { setApplicationBadge, unreadChanged } from "./app-badge";
import { hasHiddenNameCharacters } from "../names.ts";
import { forgetDrafts } from "../chat/drafts.ts";
import { forgetStartup } from "../spaces/startup.ts";

export interface Account extends PersonPicture {
  id: string;
  avatarId?: number | null;
  username: string | null;
  displayName: string | null;
  debugEnabled?: boolean;
  /** On the Caper feedback team: sees the feedback inbox and can visit reported conversations. */
  feedbackTeam?: boolean;
  /** The app-review account: only reads spaces it doesn’t own, so read-only channels say why. */
  reviewAccount?: boolean;
  /** The hover bar's three reactions: this account's most used in the last 30 days, then defaults. */
  quickReactions?: string[];
}

export function normalizeUsername(value: string) {
  return value
    .toLowerCase()
    .replace(/[^a-z0-9_]/g, "")
    .slice(0, 32);
}

export function usernameError(value: string) {
  if (!/^[a-z0-9_]{3,32}$/.test(value)) return "Use 3–32 lowercase letters, numbers, or underscores.";
}

/** `saved` is the account's current name: one stored before the invisible-character rule stays savable unchanged. */
export function displayNameError(value: string, saved?: string | null) {
  const name = value.trim();
  if (!name) return "Enter a display name.";
  if (name !== saved?.trim() && hasHiddenNameCharacters(name))
    return "Display names cannot contain invisible or text-direction characters.";
}

export class AccountApiError extends Error {
  readonly status: number;
  readonly attemptsRemaining?: number;
  readonly code?: string;
  /** Seconds until a rate-limited request may be retried. */
  readonly retryAfterSeconds?: number;

  constructor(status: number, message: string, attemptsRemaining?: number, code?: string, retryAfterSeconds?: number) {
    super(message);
    this.status = status;
    this.attemptsRemaining = attemptsRemaining;
    this.code = code;
    this.retryAfterSeconds = retryAfterSeconds;
  }
}

let currentAccount: Account | undefined;
let profileRevision = 0;
const accountListeners = new Set<() => void>();

function rememberAccount<T extends Account | null>(account: T): T {
  const next = account ?? undefined;
  const changed = JSON.stringify(currentAccount) !== JSON.stringify(next);
  if (!changed) return (currentAccount ?? null) as T;
  // Another account's (or a signed-out) spaces screen must never be drawn.
  forgetStartup(account?.id);
  if (account === null || (currentAccount && currentAccount.id !== account.id)) {
    setApplicationBadge(0);
    unreadChanged();
  }
  currentAccount = next;
  for (const listener of accountListeners) listener();
  return account;
}

export function getRememberedAccount() {
  return currentAccount;
}

export function subscribeAccount(listener: () => void) {
  accountListeners.add(listener);
  return () => void accountListeners.delete(listener);
}

/** The saved account (names and picture) wins over retained or in-flight member/peer snapshots. */
export function withAccountProfile<T extends { id: string; username?: string | null; displayName?: string | null }>(
  person: T,
  account: Account | undefined,
): T {
  if (person.id !== account?.id || !account.username || !account.displayName) return person;
  const named =
    person.username === account.username && person.displayName === account.displayName
      ? person
      : { ...person, username: account.username, displayName: account.displayName };
  return withPicture(named, account);
}

/** Someone's latest known names and picture: a live update for them, and the saved account for you. */
export function withLatestProfile<T extends { id: string; username?: string | null; displayName?: string | null }>(
  person: T,
  account: Account | undefined,
  profiles: Profiles,
): T {
  return withAccountProfile(withProfile(person, profiles.get(person.id)), account);
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const response = await fetch(path, {
    credentials: "same-origin",
    ...init,
    headers: init?.body ? { "content-type": "application/json", ...init.headers } : init?.headers,
  });
  if (!response.ok) {
    const body = (await response.json().catch(() => null)) as {
      error?: unknown;
      attemptsRemaining?: number;
      code?: string;
      retryAfterSeconds?: number;
    } | null;
    // Proxies and gateways answer with their own JSON (`{"error": true, ...}`); only an API message is a message.
    const message = typeof body?.error === "string" ? body.error : "Account request failed";
    throw new AccountApiError(response.status, message, body?.attemptsRemaining, body?.code, body?.retryAfterSeconds);
  }
  return response.status === 204 ? (undefined as T) : (response.json() as Promise<T>);
}

export async function getAccount(): Promise<Account | null> {
  const revision = profileRevision;
  try {
    const account = await request<Account>("/api/account/me");
    return revision === profileRevision ? rememberAccount(account) : (currentAccount ?? null);
  } catch (error) {
    if (error instanceof AccountApiError && error.status === 401) return rememberAccount(null);
    throw error;
  }
}

export interface EmailCodeChallenge {
  challengeId: string;
  resendAfterSeconds?: number;
  resendsRemaining?: number;
  reused?: boolean;
}

export function requestEmailCode(email: string) {
  return request<EmailCodeChallenge>("/api/auth/email/request", {
    method: "POST",
    body: JSON.stringify({ email }),
  });
}

export async function verifyEmailCode(challengeId: string, code: string) {
  const result = await request<{ account: Account }>("/api/auth/email/verify", {
    method: "POST",
    body: JSON.stringify({ challengeId, code, tokenTransport: "cookie" }),
  });
  return rememberAccount(result.account);
}

export interface ProfileAvatar {
  avatarId: number;
  avatarAsset: string | null;
  expectedAvatarId: number | null;
  expectedAvatarAsset: string | null;
}

export async function updateProfile(username: string, displayName: string, avatar?: ProfileAvatar) {
  const account = await request<Account>("/api/account/profile", {
    method: "POST",
    body: JSON.stringify({ username, displayName, avatar }),
  });
  return rememberSavedAccount(account);
}

/** A saved change (profile or picture): it updates the whole running client and
 * wins over account reads that were already in flight. */
export function rememberSavedAccount(account: Account) {
  profileRevision++;
  return rememberAccount(account);
}

/** Back to the saved mascot; `avatarId` never changes. */
export async function removeAvatar() {
  return rememberSavedAccount(await request<Account>("/api/account/avatar", { method: "DELETE" }));
}

export async function regenerateAvatar() {
  const owner = currentAccount?.id;
  const saved = await request<Account>("/api/account/avatar/regenerate", { method: "POST" });
  return currentAccount?.id === owner ? rememberSavedAccount(saved) : saved;
}

export interface PreviousPicture {
  avatarAsset: string;
  avatarUrl?: string;
}

export function getAvatarHistory(cursor?: string | null) {
  return request<{ pictures: PreviousPicture[]; nextCursor: string | null }>(
    `/api/account/avatar/history${cursor ? `?cursor=${encodeURIComponent(cursor)}` : ""}`,
  );
}

/** Selecting a retained picture is a save, not an upload. A stale chooser cannot replace a newer choice. */
export async function selectAvatar(avatarAsset: string, expectedAvatarAsset: string | null) {
  const owner = currentAccount?.id;
  const saved = await request<Account>("/api/account/avatar/select", {
    method: "POST",
    body: JSON.stringify({ avatarAsset, expectedAvatarAsset }),
  });
  // A response from an account we signed out of must not sign it back in.
  return currentAccount?.id === owner ? rememberSavedAccount(saved) : saved;
}

/** Browser storage key for the chat capability minted from the account session. */
export const CHAT_SESSION_KEY = "caper.chat.session";

export async function logout() {
  await request<void>("/api/auth/logout", { method: "POST" });
  if (currentAccount) forgetDrafts(currentAccount.id);
  rememberAccount(null);
  // Logout revokes the capability too; don't leave it or the identity behind.
  try {
    localStorage.removeItem(CHAT_SESSION_KEY);
  } catch {
    /* Storage is optional. */
  }
}
