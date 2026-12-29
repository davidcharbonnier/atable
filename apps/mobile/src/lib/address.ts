export type Addresses = {
  /** Plain HTTP is fine: used only on the named Wi-Fi networks. */
  home: string;
  /** HTTPS, used everywhere else. */
  external: string;
  /** Wi-Fi names, as the user typed them. */
  networks: string[];
};

/** A URL ready to have paths appended, or `null` if it is not one. */
export function normalize(address: string): string | null {
  const match = /^(https?):\/\/[^\s/?#@]+$/i.exec(address.trim().replace(/\/+$/, ''));
  return match ? match[0] : null;
}

/**
 * The server to talk to from the current network. Away from the named networks only HTTPS will
 * do: the token must never go to a stranger's device that has the home server's local address.
 */
export function chooseAddress(addresses: Addresses, ssid: string | null): string | null {
  const home = normalize(addresses.home);
  if (home && ssid !== null && addresses.networks.includes(ssid)) return home;
  const external = normalize(addresses.external);
  return external?.toLowerCase().startsWith('https://') ? external : null;
}
