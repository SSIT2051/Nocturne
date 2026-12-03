import type { Metadata, Viewport } from "next";
import "./globals.css";
import { ConnectionProvider } from "@/lib/connection";

export const metadata: Metadata = {
  title: "Nocturne — private internet, paid in NOCT",
  description:
    "A peer to peer VPN where relays are paid in NOCT for the bandwidth they serve. Encrypted end to end, verified on chain.",
  applicationName: "Nocturne",
};

export const viewport: Viewport = {
  width: "device-width",
  initialScale: 1,
  colorScheme: "dark",
};

export default function RootLayout({
  children,
}: {
  children: React.ReactNode;
}) {
  return (
    <html lang="en" className="dark">
      <body className="font-sans antialiased">
        <ConnectionProvider>{children}</ConnectionProvider>
      </body>
    </html>
  );
}
