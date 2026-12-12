import * as React from "react";

import { cn } from "@/lib/utils";

/** 入力欄の見た目 (Input・Textarea・NativeSelect で共通) */
export const fieldClassName =
	"w-full rounded-md border border-input bg-background px-3 text-sm placeholder:text-muted-foreground disabled:cursor-not-allowed disabled:opacity-55 aria-[invalid=true]:border-destructive";

export interface InputProps
	extends React.InputHTMLAttributes<HTMLInputElement> {}

const Input = React.forwardRef<HTMLInputElement, InputProps>(
	({ className, type, ...props }, ref) => {
		return (
			<input
				type={type}
				className={cn(
					fieldClassName,
					"h-9 file:border-0 file:bg-transparent file:text-sm file:font-medium",
					className,
				)}
				ref={ref}
				{...props}
			/>
		);
	},
);
Input.displayName = "Input";

export { Input };
