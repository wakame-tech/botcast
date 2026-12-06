import * as React from "react";

import { cn } from "@/lib/utils";
import { fieldClassName } from "./input";

export interface NativeSelectProps
	extends React.SelectHTMLAttributes<HTMLSelectElement> {}

/** ブラウザの select を入力欄と同じ見た目にしたもの */
const NativeSelect = React.forwardRef<HTMLSelectElement, NativeSelectProps>(
	({ className, ...props }, ref) => {
		return (
			<select
				className={cn(fieldClassName, "h-9", className)}
				ref={ref}
				{...props}
			/>
		);
	},
);
NativeSelect.displayName = "NativeSelect";

export { NativeSelect };
