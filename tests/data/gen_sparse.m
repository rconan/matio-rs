% Sparse fixtures for tests/pure_sparse.rs; each X has a dense copy X_full
rng(0);
sp_real = sparse([1 3 2 3], [1 1 2 4], [1.5 -2 3 4], 3, 4);
sp_complex = sparse([1 2], [2 2], [1+2i, -3i], 2, 3);
sp_logical = sparse(logical([1 0 0; 0 0 1]));
sp_empty = sparse(3, 4);
sp_zero = sparse(0, 0);
sp_rand = sprand(20, 30, 0.1);
sp_int = sparse([1 2], [1 3], [1 2], 2, 3);   % small integers: may be stored compactly
sp_slack = spalloc(5, 5, 10); sp_slack(2, 3) = 7;  % nzmax > nnz
names = {'sp_real','sp_complex','sp_logical','sp_empty','sp_zero','sp_rand','sp_int','sp_slack'};
for k = 1:numel(names)
    eval([names{k} '_full = full(' names{k} ');']);
end
save('matlab_sparse.mat', '-regexp', '^sp_', '-v7');
save('matlab_sparse_v6.mat', '-regexp', '^sp_', '-v6');
save('matlab_sparse_v73.mat', '-regexp', '^sp_', '-v7.3');
