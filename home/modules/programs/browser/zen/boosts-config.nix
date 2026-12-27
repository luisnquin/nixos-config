{
  "app.encore.dev".zaps = [
    "[data-slot='panel']:has(a[href*='/docs/quick-start'])"
  ];

  "www.facebook.com".zaps = [
    "li:has(a[href^='/reel/'])"
    "li:has(a[href^='/groups/'])"
    "[role='navigation']:has(a[href*='/saved/'])"
    "[aria-label='Menú de Facebook']"
  ];

  "github.com".zaps = [
    "[data-testid='top-bar-actions'] > div:has(#copilot-chat-header-button)"
    "[data-testid='top-bar-actions'] > div:has(#copilot-chat-header-button) + div"
    "header nav li:has(> a[href*='/agents'])"
    "header nav li:has(> a[href$='/projects'])"
    "header nav li:has(> a[href$='/security'])"
  ];

  "x.com".zaps = [
    "nav a[href='/i/grok']"
    "nav a[href='/i/jf/creators/studio']"
    "nav a[href='/compose/articles']"
    "nav a[href='/i/premium_sign_up']"
    "#sidebar-compose-post"
    "main header [role='tablist']"
    "aside section:has(a[href^='/i/premium_sign_up'])"
    "aside section:has(a[href^='/i/connect_people'])"
    "[data-slot='xds-dock-window']:has(button[aria-label*='Grok'])"
  ];

  "www.youtube.com" = {
    name = "No Shorts";
    zaps = [
      "grid-shelf-view-model:has(ytm-shorts-lockup-view-model)"
      "#voice-search-button button"
      "ytd-masthead #buttons > ytd-button-renderer:first-child .ytSpecButtonShapeNextIcon"
      ".you-chat-entrypoint-button button"
    ];
  };
}
