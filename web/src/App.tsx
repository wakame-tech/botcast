import { AvatarMenu } from "@/components/AvatarMenu";
import { Player } from "@/components/player/Player";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { Outlet } from "@tanstack/react-router";
import { useState } from "react";

export function App() {
	const [queryClient] = useState(() => new QueryClient());

	return (
		<QueryClientProvider client={queryClient}>
			<AvatarMenu />
			<Outlet />
			<Player />
		</QueryClientProvider>
	);
}
