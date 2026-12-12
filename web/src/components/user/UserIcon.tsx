import Avatar from "boring-avatars";

/** ユーザーのアバター (ID から作る模様。teal と灰色) */
export function UserAvatar({
	userId,
	size = "2rem",
}: {
	userId: string;
	size?: string;
}) {
	return (
		<Avatar
			name={userId}
			colors={["#14b8a6", "#e5e5e5", "#737373"]}
			variant="beam"
			size={size}
		/>
	);
}
