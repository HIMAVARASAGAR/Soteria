import React from "react";

export type LogoState = "idle" | "thinking" | "acting" | "error";

interface Props {
  size?: number;
  state?: LogoState;
}

/** Pure flat soft-edge `</>` Soteria brand mark matching the macOS app icon & logo. */
export const SoteriaLogo: React.FC<Props> = ({ size = 20, state = "idle" }) => {
  const strokeColor =
    state === "acting"
      ? "var(--accent)"
      : state === "error"
        ? "var(--danger)"
        : "currentColor";

  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 100 100"
      fill="none"
      aria-label="Soteria"
      style={{
        display: "block",
        color: "var(--text-primary)",
        transform: state === "thinking" || state === "acting" ? "rotate(180deg)" : "none",
        transition: "transform 420ms cubic-bezier(0.22, 1, 0.36, 1)",
      }}
    >
      <path
        d="M29 34 C23 39.6 14.4 47.7 12 50 C14.4 52.3 23 60.4 29 66"
        stroke={strokeColor}
        strokeWidth="10.5"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <path
        d="M71 34 C77 39.6 85.6 47.7 88 50 C85.6 52.3 77 60.4 71 66"
        stroke={strokeColor}
        strokeWidth="10.5"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
      <line
        x1={state === "thinking" || state === "acting" ? 50 : 55.5}
        y1={state === "thinking" || state === "acting" ? 50 : 26}
        x2={state === "thinking" || state === "acting" ? 50 : 44.5}
        y2={state === "thinking" || state === "acting" ? 50 : 74}
        stroke={strokeColor}
        strokeWidth={state === "thinking" || state === "acting" ? 15.5 : 10.5}
        strokeLinecap="round"
      />
    </svg>
  );
};
