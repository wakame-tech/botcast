import { useSession } from "@/hooks/useSession";
import { Navigate, createLazyFileRoute } from "@tanstack/react-router";

export const Route = createLazyFileRoute("/voices/")({
	component: VoicesRedirect,
});

/** 声の一覧はマイページのタブに移した */
function VoicesRedirect() {
	const { userId } = useSession();
	if (!userId) return <Navigate to="/signin" replace />;
	return (
		<Navigate
			to="/users/$userId"
			params={{ userId }}
			search={{ tab: "voices" }}
			replace
		/>
	);
}
