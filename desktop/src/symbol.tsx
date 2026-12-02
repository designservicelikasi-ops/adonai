// Instrument selected in the top bar, shared by the tick pages.
import { createContext, useContext } from "react";

export const SymbolCtx = createContext<{ symbol: string; setSymbol: (s: string) => void; symbols: string[] }>({ symbol: "", setSymbol: () => {}, symbols: [] });
export const useSymbol = () => useContext(SymbolCtx);
