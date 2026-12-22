"""Prepare one unsigned issuer action for the internal sponsor test. No network or signing."""
import argparse
import hashlib
import json
import re
from pathlib import Path

BMNRC = 'a06661c7f8d40f69513fef41e38ead219dfe0cb586ecb45ae6b894859365f8e580c9b997075817742f128052f3ae41d6'
PFUSDC = 'c72ae06a60d65e7e4c637baf8733737576b483347ef8f09c4fb580b49e8d4125a2e101d963e5efb9566c14dffc525a8c'
COIN = 1_000_000


def digest(s):
    return hashlib.sha3_384(s.encode()).hexdigest()


def prepare(action, wallet, source, nav, family, height, route):
    rid = 'NATIVE_ONLY-' + wallet
    issuer = nav['issuer']
    if not re.fullmatch(r'pf[0-9a-f]{64}', wallet) or wallet == issuer:
        raise ValueError('expected a separate sponsor address')
    if (route is None) != (action == 'init') or route and route['route_id'] != rid:
        raise ValueError('wrong phase or wallet')
    if route and route['route_trust_class'] != 'NATIVE_ONLY':
        raise ValueError('wrong route class')
    common = dict(operator=issuer, route_id=rid)
    if action == 'pause':
        return dict(operation='pftl_uniswap_route_pause', **common, paused=True)
    if action == 'fund':
        if not route.get('live_value_enabled', False) or route['v2'].get('locked_owner_atoms') is not None:
            raise ValueError('cannot issue twice or fund a closed route')
        return dict(operation='pftl_uniswap_redemption_fund', funder=issuer, route_id=rid,
                    amount_atoms=8*COIN, funding_sequence=1, settlement_asset_id=source,
                    funding_nonce=digest(rid + '-owner')[:64])
    if action in ('init', 'open') and (nav['circulating_supply'] or nav['nav_per_unit'] != COIN):
        raise ValueError('opening requires zero supply at one dollar')
    epoch = route['v2']['route_epoch'] + 1 if route else 1
    p = dict(policy_epoch=epoch, issue_multiplier_bps=10050, redeem_multiplier_bps=9995,
             issue_capacity_atoms=COIN, redeem_capacity_atoms=COIN, max_order_atoms=COIN,
             min_order_atoms=COIN, valid_from_height=height+1, expires_at_height=height+81,
             max_nav_age_blocks=80, pricing_nav_epoch=nav['finalized_epoch'],
             pricing_reserve_packet_hash=nav['finalized_reserve_packet_hash'])
    p['policy_hash'] = digest('postfiat.pftl_uniswap.primary_market_policy.v2\0' +
                              ''.join(f'{k}={v}\n' for k, v in p.items()))
    config = digest(f'{rid}-{epoch}')
    if action == 'init':
        inert = '0x' + '11'*20
        return dict(operation='pftl_uniswap_route_init_v2', **common, route_config_digest=config,
                    native_nav_asset_id=nav['asset_id'], settlement_asset_id=family,
                    opening_inventory_atoms=0, opening_inventory_holder='', handoff_controller=inert,
                    settlement_adapter=inert, wrapped_navcoin_token=inert, ethereum_chain_id=1,
                    route_supply_cap_atoms=COIN, packet_notional_cap_atoms=1,
                    latest_finalized_nav_epoch=nav['finalized_epoch'], return_finality_blocks=1,
                    route_epoch=1, outbound_verification_class='TRUSTLESS_FINALITY',
                    return_verification_class='BFT_CHECKPOINT', live_value_enabled=False,
                    ethereum_verification_policy=dict(authority_epoch=1, committee_root=[1]*48,
                        minimum_confirmations=1, handoff_controller_code_hash=[1]*32,
                        wrapped_navcoin_code_hash=[1]*32), primary_market_policy=p)
    if action in ('close', 'withdraw') and (not route['paused'] or route['authorized_valid_supply_atoms']
            or route.get('live_value_enabled', False) != (action == 'close') or route['v2'].get('active_reservations')):
        raise ValueError('pause, settle all public claims and close before withdrawing')
    return dict(operation='pftl_uniswap_route_epoch_advance', **common, prior_route_epoch=epoch-1,
                next_route_epoch=epoch, next_route_config_digest=config,
                live_value_enabled=action in ('open', 'roll'), next_primary_market_policy=p,
                settlement_source_asset_ids=[] if action == 'withdraw' else [source])


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('action', choices='init open fund pause roll close withdraw'.split())
    parser.add_argument('state', type=Path, help='verified policy-operator inspect JSON')
    parser.add_argument('wallet')
    parser.add_argument('source', help='current counted Solana PFUSDC series')
    a = parser.parse_args()
    state = json.loads(a.state.read_text())
    ledger = state['ledger']
    nav, = [n for n in ledger['nav_assets'] if n['asset_id'] == BMNRC]
    definition, = [d for d in ledger['asset_definitions'] if d['asset_id'] == a.source]
    if definition.get('asset_family_id') != PFUSDC:
        parser.error('wrong PFUSDC source')
    routes = [r for r in ledger.get('pftl_uniswap_routes', []) if r['native_nav_asset_id'] == BMNRC]
    route, = routes or [None]
    print(json.dumps(prepare(a.action, a.wallet, a.source, nav, PFUSDC, state['height'], route)))
