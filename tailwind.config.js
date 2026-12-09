/** @type {import('tailwindcss').Config} */
module.exports = {
  darkMode: "class",
  content: ["./ui/index.html", "./ui/js/**/*.js"],
  theme: {
    extend: {
      fontFamily: {
        sans: ["Inter", "system-ui", "sans-serif"],
        mono: ["JetBrains Mono", "monospace"],
      },
      colors: {
        calibre: {
          bg: "#1e1e1e",
          toolbar: "#2b2b2b",
          panel: "#232324",
          rowAlt: "#272729",
          rowHover: "#303136",
          select: "#2563eb",
          border: "#38383c",
          status: "#181819",
        },
        gh: {
          bg: "#0d1117",
          canvas: "#161b22",
          border: "#30363d",
          text: "#c9d1d9",
          muted: "#8b949e",
          link: "#58a6ff",
        },
      },
    },
  },
  plugins: [],
};
