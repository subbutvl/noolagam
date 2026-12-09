// foliate-js ships plain JavaScript; it registers the <foliate-view> element.
declare module "foliate-js/view.js";
declare module "foliate-js/overlayer.js" {
  export const Overlayer: { highlight: unknown; underline: unknown };
}
