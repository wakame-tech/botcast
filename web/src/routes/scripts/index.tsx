import { useSession } from "@/hooks/useSession";
import { Navigate, createFileRoute } from "@tanstack/react-router";

export const Route = createFileRoute("/scripts/")({
	component: ScriptsRedirect,
});

/** スクリプトの一覧はマイページのタブに移した */
function ScriptsRedirect() {
	const { userId } = useSession();
	if (!userId) return <Navigate to="/signin" replace />;
	return (
		<Navigate
			to="/users/$userId"
			params={{ userId }}
			search={{ tab: "scripts" }}
			replace
		/>
	);
}
