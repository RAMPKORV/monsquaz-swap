// Stylelint: the source gate from docs/CSS_STANDARD.md (MSW-144).
//
// The design gate (scripts/design-check.sh) is the rendered authority. This
// file checks the SCSS source: tokens, duplicate selectors and declarations,
// order, nesting, IDs, and the BEM class pattern. Rules that the standard
// assigns to the gate are not duplicated here. In particular, `!important`
// stays with the gate: stylelint's declaration-no-important cannot exempt the
// animation, transition, and scroll-behavior motion exception that
// design/policy.json allows.
const bem = /^[a-z][a-z0-9-]*(?:__[a-z0-9-]+)?(?:--[a-z0-9-]+)?$/;

export default {
  customSyntax: "postcss-scss",
  extends: ["stylelint-config-standard-scss"],
  plugins: ["stylelint-order", "stylelint-declaration-strict-value"],
  rules: {
    // Raw colors live only in the token block. The design gate owns the same
    // rule on the rendered CSS; this is the fast source check.
    "color-no-hex": true,
    "function-disallowed-list": ["rgb", "rgba", "hsl", "hsla"],

    // Selector limits.
    "selector-max-id": 0,
    "selector-max-specificity": "0,3,3",
    "selector-max-compound-selectors": 3,
    "max-nesting-depth": 2,
    "selector-class-pattern": [
      bem.source,
      {
        message: "Expected a BEM class: block, block__element, block--modifier",
      },
    ],

    // One block, one set of declarations.
    "no-duplicate-selectors": true,
    "declaration-block-no-duplicate-properties": true,

    // Structural order: custom properties first, then the declarations, then
    // the nested rules and the at-rules that own a block. A blockless
    // `@include` is not listed: it emits declarations, so it can sit anywhere
    // those declarations belong in the block (docs/CSS_STANDARD.md).
    "order/order": [
      [
        "custom-properties",
        "dollar-variables",
        "declarations",
        "rules",
        { type: "at-rule", hasBlock: true },
      ],
      { unspecified: "ignore" },
    ],
    "order/properties-order": [
      [
        "position",
        "inset",
        "top",
        "right",
        "bottom",
        "left",
        "z-index",
        "display",
        "grid",
        "grid-template",
        "grid-template-areas",
        "grid-template-columns",
        "grid-template-rows",
        "grid-area",
        "grid-column",
        "grid-row",
        "flex",
        "flex-direction",
        "flex-wrap",
        "flex-flow",
        "align-items",
        "align-content",
        "justify-content",
        "place-items",
        "gap",
        "row-gap",
        "column-gap",
        "box-sizing",
        "width",
        "min-width",
        "max-width",
        "height",
        "min-height",
        "max-height",
        "margin",
        "margin-top",
        "margin-right",
        "margin-bottom",
        "margin-left",
        "padding",
        "padding-top",
        "padding-right",
        "padding-bottom",
        "padding-left",
        "overflow",
        "overflow-x",
        "overflow-y",
        "overscroll-behavior",
        "border",
        "border-top",
        "border-right",
        "border-bottom",
        "border-left",
        "border-color",
        "border-radius",
        "background",
        "background-color",
        "box-shadow",
        "color",
        "font",
        "font-family",
        "font-size",
        "font-weight",
        "line-height",
        "letter-spacing",
        "text-align",
        "text-transform",
        "text-overflow",
        "text-wrap",
        "white-space",
        "cursor",
        "opacity",
        "transition",
        "animation",
      ],
      { unspecified: "bottom" },
    ],

    // Source formatting that stylelint-config-standard-scss enables but
    // docs/CSS_STANDARD.md does not own. The MSW-144 split moves rules
    // verbatim, so none of these may reformat the stylesheet. Revisit a
    // formatter pass separately, not with a structural change.
    "alpha-value-notation": null,
    "color-function-alias-notation": null,
    "color-function-notation": null,
    "color-hex-length": null,
    "comment-empty-line-before": null,
    "custom-property-empty-line-before": null,
    "declaration-block-no-redundant-longhand-properties": null,
    "declaration-empty-line-before": null,
    "font-family-name-quotes": null,
    "media-feature-range-notation": null,
    "property-no-deprecated": null,
    "property-no-vendor-prefix": null,
    "rule-empty-line-before": null,
    "scss/comment-no-empty": null,
    "scss/dollar-variable-empty-line-before": null,
    "selector-not-notation": null,
    "shorthand-property-no-redundant-values": null,
    "value-keyword-case": null,

    // Units.
    "length-zero-no-unit": true,
    "number-max-precision": 4,
    "declaration-property-unit-disallowed-list": {
      "font-size": ["pt", "pc"],
      "line-height": ["pt", "pc"],
    },

    // The strict token rule. A raw colour, space, radius, or font size fails
    // outside the token block (docs/CSS_STANDARD.md, "Token families"). A
    // value that must stay off the scale carries `// token-exempt: <reason>`
    // on the same line, and scripts/lint-scss.mjs honours that comment.
    //
    // box-shadow is not listed: the two elevation tokens own the elevation,
    // and every other shadow is structural, such as an inset focus ring or a
    // scroll cue. A raw colour inside a shadow still fails `color-no-hex`.
    "scale-unlimited/declaration-strict-value": [
      [
        "/color$/",
        "background",
        "background-color",
        "fill",
        "stroke",
        "margin",
        "margin-top",
        "margin-right",
        "margin-bottom",
        "margin-left",
        "padding",
        "padding-top",
        "padding-right",
        "padding-bottom",
        "padding-left",
        "gap",
        "row-gap",
        "column-gap",
        "border-radius",
        "font-size",
        "letter-spacing",
        "font-weight",
        "border",
        "border-width",
        "border-top",
        "border-top-width",
        "border-right",
        "border-right-width",
        "border-bottom",
        "border-bottom-width",
        "border-left",
        "border-left-width",
        "z-index",
      ],
      {
        ignoreValues: [
          "0",
          "auto",
          "none",
          "transparent",
          "currentColor",
          // Border styles are keywords, not values on a scale.
          "solid",
          "dashed",
          "dotted",
          "double",
          "inherit",
          "initial",
          "unset",
          "/^var\\(/",
          "/^calc\\(/",
          "/^color-mix\\(/",
          "/^linear-gradient\\(/",
          "inset",
          "Canvas",
          "CanvasText",
          "Highlight",
          "HighlightText",
          "ButtonText",
          "ButtonFace",
          "Field",
          "FieldText",
          "GrayText",
          "LinkText",
          "VisitedText",
          "ActiveText",
          "AccentColor",
          "Mark",
          "MarkText",
        ],
        severity: "error",
        disableFix: true,
      },
    ],
  },
  overrides: [
    {
      // The only file that may hold a raw color: the token blocks.
      files: ["src/styles/_tokens.scss"],
      rules: {
        "color-no-hex": null,
        "function-disallowed-list": null,
        "scale-unlimited/declaration-strict-value": null,
      },
    },
  ],
};
