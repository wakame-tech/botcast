import { Slot } from "@radix-ui/react-slot";
import { type VariantProps, cva } from "class-variance-authority";
import * as React from "react";

import { cn } from "@/lib/utils";

const buttonVariants = cva(
	"inline-flex items-center justify-center gap-2 whitespace-nowrap rounded-md text-sm font-medium transition-colors disabled:pointer-events-none disabled:opacity-55",
	{
		variants: {
			variant: {
				/** 主操作: 墨色の塗り */
				default: "bg-primary text-primary-foreground hover:bg-primary/85",
				/** 削除など: 赤い文字だけ */
				destructive: "text-destructive hover:bg-muted",
				/** 副操作: 枠線だけ */
				outline: "border border-input bg-transparent hover:bg-muted",
				secondary: "bg-muted text-foreground hover:bg-muted/70",
				ghost: "text-foreground/80 hover:bg-muted hover:text-foreground",
				link: "text-brand-ink underline-offset-4 hover:underline",
			},
			size: {
				default: "h-9 px-4",
				sm: "h-8 px-3",
				lg: "h-10 px-5",
				icon: "h-9 w-9",
			},
		},
		defaultVariants: {
			variant: "default",
			size: "default",
		},
	},
);

export interface ButtonProps
	extends React.ButtonHTMLAttributes<HTMLButtonElement>,
		VariantProps<typeof buttonVariants> {
	asChild?: boolean;
}

const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(
	({ className, variant, size, asChild = false, ...props }, ref) => {
		const Comp = asChild ? Slot : "button";
		return (
			<Comp
				className={cn(buttonVariants({ variant, size, className }))}
				ref={ref}
				{...props}
			/>
		);
	},
);
Button.displayName = "Button";

export { Button, buttonVariants };
