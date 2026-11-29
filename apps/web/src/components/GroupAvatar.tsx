import Avatar, { type AvatarPerson } from "./Avatar";

/** A group DM's picture: two of its other members, overlapping. Decorative, like Avatar. */
export default function GroupAvatar({
  members,
  accountId,
}: {
  members: (AvatarPerson & { id: string; displayName: string })[];
  accountId: string | undefined;
}) {
  const others = members.filter((member) => member.id !== accountId);
  const [front, back] = others.length ? others : members;
  return (
    <span className="group-avatar" aria-hidden="true" data-single={back ? undefined : ""}>
      {back && (
        <span className="group-avatar-back">
          <Avatar person={back} name={back.displayName} />
        </span>
      )}
      <span className="group-avatar-front">
        <Avatar person={front} name={front?.displayName ?? ""} />
      </span>
    </span>
  );
}
