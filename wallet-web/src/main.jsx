import React from 'react';
import { createRoot } from 'react-dom/client';
import App from './App.jsx';

import NavcoinMarket, { loopbackMarket } from './components/NavcoinMarket.jsx';

// A local read-only entry to Trade when no wallet or network is connected.
const viewMarket = loopbackMarket && new URLSearchParams(location.search).has('navcoin-market');

createRoot(document.getElementById('root')).render(
  <React.StrictMode>
    {viewMarket ? <NavcoinMarket /> : <App />}
  </React.StrictMode>
);
