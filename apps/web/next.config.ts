import type { NextConfig } from "next";
import createNextIntlPlugin from "next-intl/plugin";

const withNextIntl = createNextIntlPlugin("./src/i18n/request.ts");

// /v1/* is proxied to core-api by src/app/v1/[...path]/route.ts using API_ORIGIN at runtime.

const config: NextConfig = {
  reactStrictMode: true,
  poweredByHeader: false,
  transpilePackages: ["@nexora/api-client", "@nexora/design-system", "@nexora/i18n"],
};

export default withNextIntl(config);
