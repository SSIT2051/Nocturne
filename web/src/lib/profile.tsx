"use client";

import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
} from "react";

export type Profile = {
  onboarded: boolean;
  wantsCrypto: boolean;
  account: string;
  address: string | null;
  createdAt: number;
};

const KEY = "nocturne.profile";

const EMPTY: Profile = {
  onboarded: false,
  wantsCrypto: false,
  account: "",
  address: null,
  createdAt: 0,
};

type ProfileApi = {
  profile: Profile;
  ready: boolean;
  finish: (wantsCrypto: boolean, account: string, address?: string | null) => void;
  enableCrypto: () => void;
  disableCrypto: () => void;
  reset: () => void;
};

const ProfileContext = createContext<ProfileApi | null>(null);

function read(): Profile {
  try {
    const raw = window.localStorage.getItem(KEY);
    if (!raw) return EMPTY;
    return { ...EMPTY, ...(JSON.parse(raw) as Partial<Profile>) };
  } catch {
    return EMPTY;
  }
}

export function ProfileProvider({ children }: { children: React.ReactNode }) {
  const [profile, setProfile] = useState<Profile>(EMPTY);
  const [ready, setReady] = useState(false);

  useEffect(() => {
    setProfile(read());
    setReady(true);
  }, []);

  const save = useCallback((next: Profile) => {
    setProfile(next);
    window.localStorage.setItem(KEY, JSON.stringify(next));
  }, []);

  const finish = useCallback(
    (wantsCrypto: boolean, account: string, address: string | null = null) => {
      save({
        onboarded: true,
        wantsCrypto,
        account,
        address,
        createdAt: Date.now(),
      });
    },
    [save]
  );

  const enableCrypto = useCallback(() => {
    save({ ...read(), wantsCrypto: true });
  }, [save]);

  const disableCrypto = useCallback(() => {
    save({ ...read(), wantsCrypto: false });
  }, [save]);

  const reset = useCallback(() => {
    window.localStorage.removeItem(KEY);
    setProfile(EMPTY);
  }, []);

  const value = useMemo<ProfileApi>(
    () => ({ profile, ready, finish, enableCrypto, disableCrypto, reset }),
    [profile, ready, finish, enableCrypto, disableCrypto, reset]
  );

  return (
    <ProfileContext.Provider value={value}>{children}</ProfileContext.Provider>
  );
}

export function useProfile(): ProfileApi {
  const context = useContext(ProfileContext);
  if (!context) {
    throw new Error("useProfile must be used inside ProfileProvider");
  }
  return context;
}
