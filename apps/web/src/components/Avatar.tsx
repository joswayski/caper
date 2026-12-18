import { memo, useCallback, useRef, useSyncExternalStore, type CSSProperties } from "react";
import { avatarUrl } from "../account/avatar";
import { getRememberedAccount, subscribeAccount } from "../account/client";
import { withPicture, type PersonPicture } from "../account/pictures";
import { getProfiles, getServerProfiles, subscribeProfiles } from "../account/profiles";
import Picture from "./Picture";

/** First character of a name, whole even when it is an emoji or other surrogate pair. */
export function initial(name: string) {
  return (Array.from(name.trim())[0] ?? "").toUpperCase();
}

/** Who an avatar shows: their saved mascot and, optionally, a custom picture. */
export interface AvatarPerson extends PersonPicture {
  /** The account ID: the signed-in account's saved picture, or a live update, wins over older snapshots. */
  id?: string;
}

const noSubscribe = () => () => {};
const getServerUndefined = () => undefined;

const AVATAR_BASE_STYLE: CSSProperties = {
  position: "relative",
  display: "grid",
  placeItems: "center",
  width: "100%",
  height: "100%",
  borderRadius: "inherit",
  backgroundColor: "var(--surface-composer)",
  backgroundSize: "100% 100%",
  backgroundRepeat: "no-repeat",
};
const avatarStyles = new Map<string, CSSProperties>();
function styleForAvatar(url?: string): CSSProperties {
  if (!url) return AVATAR_BASE_STYLE;
  let cached = avatarStyles.get(url);
  if (!cached) {
    cached = {
      position: "relative",
      display: "grid",
      placeItems: "center",
      width: "100%",
      height: "100%",
      borderRadius: "inherit",
      backgroundImage: `url('${url}')`,
      backgroundSize: "100% 100%",
      backgroundRepeat: "no-repeat",
    };
    avatarStyles.set(url, cached);
  }
  return cached;
}

/** Decorative; the adjacent account/member/author name supplies the label. */
const Avatar = memo(function Avatar({ person, name }: { person?: AvatarPerson | null; name: string }) {
  const personId = person?.id;
  const remembered = personId ? getRememberedAccount() : undefined;
  const watchAccount = !!personId && (!remembered || remembered.id === personId);
  const accountSnap = useRef<PersonPicture | undefined>(undefined);
  const getAccountPicture = useCallback(() => {
    if (!personId) return undefined;
    const acc = getRememberedAccount();
    if (!acc || acc.id !== personId) return undefined;
    const prev = accountSnap.current;
    if (
      prev &&
      prev.avatarId === acc.avatarId &&
      prev.avatarAsset === acc.avatarAsset &&
      prev.avatarUrl === acc.avatarUrl
    )
      return prev;
    return (accountSnap.current = {
      avatarId: acc.avatarId,
      avatarAsset: acc.avatarAsset,
      avatarUrl: acc.avatarUrl,
    });
  }, [personId]);
  const accountPicture = useSyncExternalStore(
    watchAccount ? subscribeAccount : noSubscribe,
    getAccountPicture,
    getServerUndefined,
  );
  const profileSnap = useRef<PersonPicture | undefined>(undefined);
  const getProfilePicture = useCallback(() => {
    if (!personId) return undefined;
    const found = getProfiles().get(personId);
    if (!found) return undefined;
    const prev = profileSnap.current;
    if (
      prev &&
      prev.avatarId === found.avatarId &&
      prev.avatarAsset === found.avatarAsset &&
      prev.avatarUrl === found.avatarUrl
    )
      return prev;
    return (profileSnap.current = {
      avatarId: found.avatarId,
      avatarAsset: found.avatarAsset,
      avatarUrl: found.avatarUrl,
    });
  }, [personId]);
  const getServerProfilePicture = useCallback(
    () => (personId ? getServerProfiles().get(personId) : undefined),
    [personId],
  );
  const latest = useSyncExternalStore(
    personId ? subscribeProfiles : noSubscribe,
    getProfilePicture,
    getServerProfilePicture,
  );
  const shown: AvatarPerson | null | undefined = accountPicture
    ? {
        avatarId: accountPicture.avatarId ?? person?.avatarId,
        avatarAsset: accountPicture.avatarAsset,
        avatarUrl: accountPicture.avatarUrl,
      }
    : person && latest
      ? withPicture(person, latest)
      : person;
  const url = avatarUrl(shown?.avatarId);
  return (
    <span
      aria-hidden="true"
      data-avatar-id={url ? shown?.avatarId : undefined}
      data-avatar-asset={shown?.avatarAsset || undefined}
      style={styleForAvatar(url)}
    >
      {url ? null : initial(name)}
      <Picture asset={shown?.avatarAsset} url={shown?.avatarUrl} />
    </span>
  );
});

export default Avatar;
