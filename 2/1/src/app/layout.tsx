import type { Metadata } from "next";
import type { ReactNode } from "react";
import "./globals.css";

export const metadata: Metadata = {
  title: "XDelta Folder Patcher – Pełna, Lite i Mini w Rust",
  description: "Patche xdelta dla całych folderów: pełna wersja, Lite i Mini – teraz napisane w Rust. Pobierz projekt, zobacz dokumentację (AGENTS.md).",
};

export default function RootLayout({ children }: { children: ReactNode }) {
  return (
    <html lang="pl">
      <body className="bg-slate-100 text-slate-900 antialiased">{children}</body>
    </html>
  );
}
