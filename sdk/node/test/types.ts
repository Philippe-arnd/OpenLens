// Checked by types.test.js, never run: what the documentation shows compiles.
import { ForgetError, OpenLens } from "../src/index.js";

const ol = new OpenLens({ host: "https://lens.example.com", key: "pk_t", eraseToken: "olt_t", project: "shop" });
ol.identify("u1", { role: "admin", created_at: new Date(), seats: 3 });
void ol.isEnabled("pro-export", "u1", { plan: "pro", properties: { seats: 12, trial: true, region: "eu" } });
ol.express({
  user: (req) => req.user?.id,
  route: (req) => (req.path.startsWith("/assets/") ? "/assets/*" : undefined),
  label: (req, res) => (res.locals.tool ? `mcp:${res.locals.tool}` : req.headers.authorization ? "token" : "web"),
});
void ol.forget("u1");
ol.forget("u1", "withdraw").catch((e: unknown) => {
  if (e instanceof ForgetError && e.retryable) console.log(e.status);
});
