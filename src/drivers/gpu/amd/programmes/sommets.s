// Programme de sommets : lit position et couleur, sans les transformer.
// s[0:1] sommets, 32 octets chacun (x y z w, r v b a)   v0 rang du sommet
	v_lshlrev_b32_e32 v0, 5, v0
	global_load_dwordx4 v[4:7], v0, s[0:1]
	global_load_dwordx4 v[8:11], v0, s[0:1] offset:16
	s_waitcnt vmcnt(0)
	exp pos0 v4, v5, v6, v7 done
	exp param0 v8, v9, v10, v11
	s_endpgm
