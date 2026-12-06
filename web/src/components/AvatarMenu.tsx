import {
	DropdownMenu,
	DropdownMenuContent,
	DropdownMenuItem,
	DropdownMenuSeparator,
	DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { UserAvatar } from "@/components/user/UserIcon";
import { useSession } from "@/hooks/useSession";
import { Link, useNavigate, useRouterState } from "@tanstack/react-router";

/** 右上のアバター。押すとマイページ・設定・サインアウト。サインインしていなければサインインへのリンク */
export function AvatarMenu() {
	const { userId, removeToken } = useSession();
	const navigate = useNavigate();
	const pathname = useRouterState({ select: (s) => s.location.pathname });

	if (!userId) {
		if (pathname === "/signin") return null;
		return (
			<Link
				to="/signin"
				className="fixed right-4 top-4 z-30 inline-flex h-9 items-center rounded-md px-3 text-sm text-foreground/80 hover:bg-muted sm:right-8 sm:top-6"
			>
				サインイン
			</Link>
		);
	}

	return (
		<div className="fixed right-4 top-4 z-30 sm:right-8 sm:top-6">
			<DropdownMenu>
				<DropdownMenuTrigger
					className="block rounded-full border-0 bg-transparent p-0"
					aria-label="メニュー"
				>
					<UserAvatar userId={userId} size="2rem" />
				</DropdownMenuTrigger>
				<DropdownMenuContent align="end" className="w-44">
					<DropdownMenuItem asChild>
						<Link to="/users/$userId" params={{ userId }}>
							マイページ
						</Link>
					</DropdownMenuItem>
					<DropdownMenuItem asChild>
						<Link
							to="/users/$userId"
							params={{ userId }}
							search={{ tab: "settings" }}
						>
							設定
						</Link>
					</DropdownMenuItem>
					<DropdownMenuSeparator />
					<DropdownMenuItem
						onSelect={() => {
							removeToken();
							navigate({ to: "/signin" });
						}}
					>
						サインアウト
					</DropdownMenuItem>
				</DropdownMenuContent>
			</DropdownMenu>
		</div>
	);
}
