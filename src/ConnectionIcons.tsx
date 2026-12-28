import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { Bluetooth, BluetoothOff, EthernetPort, Wifi, WifiOff } from "lucide-react";

type Connections = {
  network: "wifi" | "ethernet" | "offline";
  /** null = este PC não tem Bluetooth. */
  bluetooth: boolean | null;
};

const REFRESH_MS = 5000;
const NETWORK = {
  wifi: { Icon: Wifi, label: "Conectado por Wi-Fi" },
  ethernet: { Icon: EthernetPort, label: "Conectado por cabo" },
  offline: { Icon: WifiOff, label: "Sem internet" },
};

/** Internet e Bluetooth, como o Windows informa. */
export function ConnectionIcons() {
  const [now, setNow] = useState<Connections | null>(null);

  useEffect(() => {
    if (!isTauri()) return;
    const load = () => void invoke<Connections>("connections").then(setNow).catch(() => {});
    load();
    const timer = setInterval(load, REFRESH_MS);
    // Estes avisam na hora; o timer cobre o resto (Bluetooth, troca de cabo para Wi-Fi).
    const events = ["online", "offline", "focus"];
    events.forEach((name) => window.addEventListener(name, load));
    return () => {
      clearInterval(timer);
      events.forEach((name) => window.removeEventListener(name, load));
    };
  }, []);

  if (!now) return null;
  const { Icon, label } = NETWORK[now.network];
  return (
    <>
      {now.bluetooth !== null &&
        (now.bluetooth ? (
          <Bluetooth role="img" aria-label="Bluetooth ligado" />
        ) : (
          <BluetoothOff role="img" aria-label="Bluetooth desligado" />
        ))}
      <Icon role="img" aria-label={label} />
    </>
  );
}
