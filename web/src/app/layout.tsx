import type { Metadata, Viewport } from "next";
import "./globals.css";
import { ConnectionProvider } from "@/lib/connection";
import { ProfileProvider } from "@/lib/profile";
import { SettingsProvider } from "@/lib/settings";

export const metadata: Metadata = {
  title: "Nocturne — private internet, paid in NOCT",
  description:
    "A peer to peer VPN where relays are paid in NOCT for the bandwidth they serve. Encrypted end to end, verified on chain.",
  applicationName: "Nocturne",
};

export const viewport: Viewport = {
  width: "device-width",
  initialScale: 1,
  colorScheme: "dark light",
};

export default function RootLayout({
  children,
}: {
  children: React.ReactNode;
}) {
  return (
    <html lang="en" data-theme="dark" suppressHydrationWarning>
      <script
        dangerouslySetInnerHTML={{
          __html: `try{var t=localStorage.getItem("nocturne-theme");document.documentElement.dataset.theme=t==="light"?"light":"dark"}catch(e){}`,
        }}
      />
      <body className="font-sans antialiased">
        <ProfileProvider>
          <SettingsProvider>
            <ConnectionProvider>{children}</ConnectionProvider>
          </SettingsProvider>
        </ProfileProvider>
      </body>
    </html>
  );
}
