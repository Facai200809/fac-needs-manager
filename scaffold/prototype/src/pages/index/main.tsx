import { StrictMode } from "react"
import { createRoot } from "react-dom/client"
import "@/main.css"
import Page from "./Page"

// coss 主题类挂 <html>；亮色为默认，暗色加 .dark
createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Page />
  </StrictMode>,
)
