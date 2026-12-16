import { useEffect, useState } from "react";
import { Link } from "@tanstack/react-router";
import { getAccount, logout, type Account } from "./client";

export default function AccountNav({
  account: initialAccount,
  profileLabel,
}: {
  account?: Account | null;
  profileLabel?: string;
}) {
  const [account, setAccount] = useState(initialAccount);
  const [loggingOut, setLoggingOut] = useState(false);
  const [logoutFailed, setLogoutFailed] = useState(false);

  useEffect(() => {
    if (initialAccount !== undefined) return;

    let current = true;
    void getAccount()
      .then((result) => {
        if (current) setAccount(result);
      })
      .catch(() => {
        if (current) setAccount(null);
      });
    return () => {
      current = false;
    };
  }, [initialAccount]);

  if (account === undefined)
    return <span className="size-[7px] rounded-full bg-border" role="img" aria-label="Checking account" />;
  if (account === null)
    return (
      <a className="account-nav-link" href="/login">
        Sign in
      </a>
    );

  return (
    <div className="account-nav">
      <Link
        className="account-nav-link"
        to="/spaces"
        preload={account.username && account.displayName ? "render" : false}
      >
        Spaces
      </Link>
      <Link className="account-nav-link account-nav-link-profile" to="/profile">
        <span className="truncate">{profileLabel ?? (account.username ? `@${account.username}` : "Finish setup")}</span>
      </Link>
      <button
        className="account-nav-link account-nav-link-muted"
        type="button"
        disabled={loggingOut}
        onClick={() => {
          setLoggingOut(true);
          setLogoutFailed(false);
          logout().then(
            () => window.location.assign("/"),
            () => {
              // Stay signed in and say so, instead of a click that silently did nothing.
              setLoggingOut(false);
              setLogoutFailed(true);
            },
          );
        }}
      >
        {loggingOut ? (
          "Logging out…"
        ) : logoutFailed ? (
          // Narrow screens show only the action, so the profile link keeps its room.
          <span role="alert">
            <span className="max-[560px]:sr-only">Couldn’t log out. </span>Try again
          </span>
        ) : (
          "Log out"
        )}
      </button>
    </div>
  );
}
