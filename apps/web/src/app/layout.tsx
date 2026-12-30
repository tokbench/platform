import type { Metadata } from "next";
import { Archivo, Geist_Mono } from "next/font/google";
import "./globals.css";

const archivo = Archivo({
  variable: "--font-archivo",
  subsets: ["latin"],
  axes: ["wdth"],
});

const geistMono = Geist_Mono({
  variable: "--font-geist-mono",
  subsets: ["latin"],
});

export const metadata: Metadata = {
  metadataBase: new URL("https://tokbench.app"),
  title: "TokBench",
  description:
    "Small, busy loops from software you already use. Your coding agent rewrites one for your exact CPU, and the fastest verified answer holds the record.",
  openGraph: {
    title: "TokBench",
    description:
      "Your compiler left 21× on the table. Hold the record for your CPU.",
    url: "https://tokbench.app",
    siteName: "TokBench",
    type: "website",
  },
};

export default function RootLayout({ children }: LayoutProps<"/">) {
  return (
    <html
      lang="en"
      className={`${archivo.variable} ${geistMono.variable} h-full antialiased`}
    >
      <body className="min-h-full">{children}</body>
    </html>
  );
}
